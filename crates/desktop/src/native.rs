//! Windows-specific hooks. All event handlers and COM references stay on Tao's UI thread.
use super::{Action, Outcome, Proxy, updates::Live};
use lux_core::{Policy, web_url};
use lux_filter::Rules;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{BOOL, Interface, PWSTR, w};
use wry::{WebView, WebViewExtWindows};

#[derive(Clone)]
pub struct Services {
    pub rules: Rc<Rules>,
    pub network: Live,
    pub blocked: Rc<Cell<usize>>,
    pub downloads: Rc<RefCell<Vec<ICoreWebView2DownloadOperation>>>,
    pub proxy: Proxy,
}

fn kind(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        _ => "other",
    }
}

impl Services {
    pub fn attach(&self, view: &WebView) -> Outcome<()> {
        let web = view.webview();
        let env = view.environment();
        let services = self.clone();
        let proxy = self.proxy.clone();
        let downloads = self.downloads.clone();
        let notify = self.proxy.clone();
        let context = self.proxy.clone();
        let mut token = 0;
        // SAFETY: Wry owns this live WebView on the current STA. Handlers own their
        // captures, never borrow stack data, and consume each COM string exactly once.
        unsafe {
            let menu = env.cast::<ICoreWebView2Environment9>()?;
            web.cast::<ICoreWebView2_22>()?
                .AddWebResourceRequestedFilterWithRequestSourceKinds(
                    w!("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?;
            web.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    let (Some(web), Some(args)) = (sender, args) else {
                        return Ok(());
                    };
                    let request = args.Request()?;
                    let mut raw = PWSTR::null();
                    request.Uri(&mut raw)?;
                    let target = take_pwstr(raw);
                    let Ok(url) = url::Url::parse(&target) else {
                        return Ok(());
                    };
                    if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
                        return Ok(());
                    }
                    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
                    args.ResourceContext(&mut ctx)?;
                    let mut src = PWSTR::null();
                    web.Source(&mut src)?;
                    let source = take_pwstr(src);
                    let mut m = PWSTR::null();
                    request.Method(&mut m)?;
                    let method = take_pwstr(m);
                    let ty = if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                        // WebView2 uses DOCUMENT for both navigation and iframes.
                        // A previous page can still be the source during navigation.
                        let mut dest = PWSTR::null();
                        if request
                            .Headers()?
                            .GetHeader(w!("Sec-Fetch-Dest"), &mut dest)
                            .is_ok()
                            && matches!(take_pwstr(dest).as_str(), "iframe" | "frame")
                        {
                            "subdocument"
                        } else {
                            "document"
                        }
                    } else {
                        kind(ctx)
                    };
                    if !services.rules.allows(&url)
                        || services
                            .network
                            .read()
                            .unwrap_or_else(|p| p.into_inner())
                            .blocks(&target, &source, ty, &method)
                    {
                        let response = env.CreateWebResourceResponse(
                            None,
                            403,
                            w!("Blocked by Lux"),
                            w!("Cache-Control: no-store"),
                        )?;
                        args.SetResponse(&response)?;
                        services.blocked.set(services.blocked.get() + 1);
                        let _ = services.proxy.send_event(Action::Blocked);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                        let mut user = BOOL::default();
                        args.IsUserInitiated(&mut user)?;
                        if user.as_bool() {
                            let mut link = PWSTR::null();
                            args.Uri(&mut link)?;
                            let link = take_pwstr(link);
                            if web_url(&link).is_ok() {
                                let _ = proxy.send_event(Action::Open(link));
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(
                &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let target = args.ContextMenuTarget()?;
                    let mut has = BOOL::default();
                    target.HasLinkUri(&mut has)?;
                    if !has.as_bool() {
                        return Ok(());
                    }
                    let mut raw = PWSTR::null();
                    target.LinkUri(&mut raw)?;
                    let link = take_pwstr(raw);
                    if web_url(&link).is_err() {
                        return Ok(());
                    }
                    let item = menu.CreateContextMenuItem(
                        w!("Open link in new tab"),
                        None,
                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                    )?;
                    let tx = context.clone();
                    item.add_CustomItemSelected(
                        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                            let _ = tx.send_event(Action::Open(link.clone()));
                            Ok(())
                        })),
                        &mut 0,
                    )?;
                    args.MenuItems()?.InsertValueAtIndex(0, &item)
                })),
                &mut token,
            )?;
            web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        // Leave destinations, prompts and file safety decisions to WebView2.
                        downloads.borrow_mut().push(args.DownloadOperation()?);
                        let _ = notify.send_event(Action::Refresh);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }
    pub fn control(&self, id: usize, op: &str) -> Outcome<()> {
        let item = self
            .downloads
            .borrow()
            .get(id)
            .cloned()
            .ok_or("Download no longer available")?;
        // SAFETY: the retained operation and its controller share the UI thread.
        unsafe {
            match op {
                "pause" => item.Pause()?,
                "resume" => item.Resume()?,
                "cancel" => item.Cancel()?,
                _ => return Err("Unknown download command".into()),
            }
        }
        Ok(())
    }
    pub fn snapshot(&self) -> Vec<Value> {
        self.downloads
            .borrow()
            .iter()
            .enumerate()
            .map(|(i, d)| {
                details(d, i)
                    .unwrap_or_else(|_| json!({"id":i,"name":"Download","status":"Unavailable"}))
            })
            .collect()
    }
}

fn details(d: &ICoreWebView2DownloadOperation, id: usize) -> windows::core::Result<Value> {
    let mut path = PWSTR::null();
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
    let (mut bytes, mut total, mut resume) = (0, -1, BOOL::default());
    // SAFETY: valid COM out parameters, read on the owning UI thread.
    let path = unsafe {
        d.State(&mut state)?;
        d.BytesReceived(&mut bytes)?;
        d.TotalBytesToReceive(&mut total)?;
        if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            d.InterruptReason(&mut reason)?;
            d.CanResume(&mut resume)?;
        }
        d.ResultFilePath(&mut path)?;
        take_pwstr(path)
    };
    let name = std::path::Path::new(&path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let status = match state {
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "Complete",
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => "Downloading",
        _ if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "Canceled",
        _ if resume.as_bool() && reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => {
            "Paused"
        }
        _ if resume.as_bool() => "Interrupted",
        _ => "Stopped",
    };
    Ok(json!({"id":id,"name":name,"path":path,"bytes":bytes,"total":total,"status":status}))
}
