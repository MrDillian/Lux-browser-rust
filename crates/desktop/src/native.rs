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

use std::collections::{BTreeMap, VecDeque};

type Removal = Box<dyn FnOnce() -> windows::core::Result<()>>;

#[derive(Default)]
pub struct Hooks {
    closing: Rc<Cell<bool>>,
    menu: Rc<Cell<Option<Removal>>>,
    remove: Vec<Removal>,
}
fn remove_one(remove: Removal) {
    if remove().is_err() {
        eprintln!("Lux: WebView2 handler removal failed");
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        self.closing.set(true);
        if let Some(remove) = self.menu.take() {
            remove_one(remove)
        }
        while let Some(remove) = self.remove.pop() {
            remove_one(remove)
        }
    }
}

#[derive(Default)]
pub struct Transfers {
    next: usize,
    // Each operation is stored with the ID of the page that started it.
    live: BTreeMap<usize, (usize, ICoreWebView2DownloadOperation)>,
    history: BTreeMap<usize, Value>,
    order: VecDeque<usize>,
}
impl Transfers {
    pub fn len(&self) -> usize {
        self.live.len() + self.history.len()
    }
    pub fn running(&self) -> bool {
        !self.live.is_empty()
    }
    fn add(&mut self, page: usize, d: ICoreWebView2DownloadOperation) {
        self.live.insert(self.next, (page, d));
        self.next += 1;
    }
    fn archive(&mut self, id: usize, data: Value) {
        if self.history.insert(id, data).is_none() {
            self.order.push_back(id);
        }
        while self.history.len() > 64 {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.history.remove(&oldest);
        }
    }
}

pub fn restrict(view: &WebView, toolbar: bool) -> Outcome<()> {
    // SAFETY: settings belong to a live controller on the UI STA.
    unsafe {
        let settings = view.webview().Settings()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetIsWebMessageEnabled(toolbar)?;
    }
    Ok(())
}

/// Show WebView2's own download prompt. The user makes any Keep or Delete decision there.
pub fn show_downloads(view: &WebView) -> Outcome<()> {
    // SAFETY: the controller is live on the UI STA.
    unsafe {
        let web = view.webview().cast::<ICoreWebView2_9>()?;
        // Hiding a page hides the dialog but leaves it marked open, which makes Open a no-op.
        web.CloseDefaultDownloadDialog()?;
        web.OpenDefaultDownloadDialog()?;
    }
    Ok(())
}

#[derive(Clone)]
pub struct Services {
    pub rules: Rc<Rules>,
    pub network: Live,
    pub blocked: Rc<Cell<usize>>,
    pub blocked_queued: Rc<Cell<bool>>,
    pub next_page: Rc<Cell<usize>>,
    pub downloads: Rc<RefCell<Transfers>>,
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
    pub fn attach(&self, view: &WebView, id: usize) -> Outcome<Hooks> {
        restrict(view, false)?;
        let mut hooks = Hooks::default();
        let current = hooks.menu.clone();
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
            let owner = web.cast::<ICoreWebView2_22>()?;
            owner.AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;

            hooks.remove.push(Box::new(move || {
                owner.RemoveWebResourceRequestedFilterWithRequestSourceKinds(
                    w!("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )
            }));
            let closing = hooks.closing.clone();
            web.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                    if closing.get() {
                        return Ok(());
                    }
                    let (Some(web), Some(args)) = (sender, args) else {
                        return Ok(());
                    };
                    let result = (|| -> windows::core::Result<()> {
                        let request = args.Request()?;
                        let mut raw = PWSTR::null();
                        request.Uri(&mut raw)?;
                        let target = take_pwstr(raw);
                        let url = url::Url::parse(&target).map_err(|_| {
                            windows::core::Error::from_hresult(windows::core::HRESULT(-2147024809))
                        })?;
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
                            if !services.blocked_queued.replace(true) {
                                let _ = services.proxy.send_event(Action::Blocked);
                            }
                        }
                        Ok(())
                    })();
                    if result.is_err() {
                        let _ = services.proxy.send_event(Action::Notice(
                            "Network filter error. Request blocked where possible.".into(),
                        ));
                        let response = env.CreateWebResourceResponse(
                            None,
                            503,
                            w!("Filter unavailable"),
                            w!("Cache-Control: no-store"),
                        )?;
                        args.SetResponse(&response)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let owner = web.clone();
            let registered = token;
            hooks.remove.push(Box::new(move || {
                owner.remove_WebResourceRequested(registered)
            }));
            let closing = hooks.closing.clone();
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if closing.get() {
                        return Ok(());
                    }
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
            let owner = web.clone();
            let registered = token;
            hooks.remove.push(Box::new(move || {
                owner.remove_NewWindowRequested(registered)
            }));
            let closing = hooks.closing.clone();
            let owner = web.cast::<ICoreWebView2_11>()?;
            owner.add_ContextMenuRequested(
                &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                    if closing.get() {
                        return Ok(());
                    }
                    let Some(args) = args else { return Ok(()) };
                    if let Some(remove) = current.take() {
                        remove_one(remove);
                    }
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
                    let mut selected = 0;
                    let closed = closing.clone();
                    item.add_CustomItemSelected(
                        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                            if !closed.get() {
                                let _ = tx.send_event(Action::Open(link.clone()));
                            }
                            Ok(())
                        })),
                        &mut selected,
                    )?;
                    let owner = item.clone();
                    let remove: Removal =
                        Box::new(move || owner.remove_CustomItemSelected(selected));
                    if let Some(old) = current.replace(Some(remove)) {
                        remove_one(old);
                    }
                    let result = args
                        .MenuItems()
                        .and_then(|items| items.InsertValueAtIndex(0, &item));
                    if result.is_err()
                        && let Some(remove) = current.take()
                    {
                        remove_one(remove)
                    }
                    result
                })),
                &mut token,
            )?;

            let registered = token;
            hooks.remove.push(Box::new(move || {
                owner.remove_ContextMenuRequested(registered)
            }));
            let closing = hooks.closing.clone();
            let owner = web.cast::<ICoreWebView2_4>()?;
            owner.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    if closing.get() {
                        return Ok(());
                    }
                    if let Some(args) = args {
                        // Leave destinations, prompts and file safety decisions to WebView2.
                        let operation = args.DownloadOperation()?;
                        downloads.borrow_mut().add(id, operation);
                        let _ = notify.send_event(Action::Refresh);
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let registered = token;
            hooks
                .remove
                .push(Box::new(move || owner.remove_DownloadStarting(registered)));

            // Wry destroys the container window on window.close(). Drop the tab with it.
            let closing = hooks.closing.clone();
            let tx = self.proxy.clone();
            web.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    if !closing.get() {
                        let _ = tx.send_event(Action::Closed(id));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let owner = web.clone();
            let registered = token;
            hooks.remove.push(Box::new(move || {
                owner.remove_WindowCloseRequested(registered)
            }));

            // Every controller is invalid once the shared browser process exits.
            let closing = hooks.closing.clone();
            let tx = self.proxy.clone();
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    args.ProcessFailedKind(&mut kind)?;
                    if !closing.get()
                        && kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                    {
                        let _ = tx.send_event(Action::Closed(id));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let owner = web.clone();
            let registered = token;
            hooks
                .remove
                .push(Box::new(move || owner.remove_ProcessFailed(registered)));

            // Subframes bypass the top-level navigation handler.
            let owner = web.cast::<ICoreWebView2_18>()?;
            owner.add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let registered = token;
            hooks.remove.push(Box::new(move || {
                owner.remove_LaunchingExternalUriScheme(registered)
            }));
        }
        Ok(hooks)
    }
    pub fn download_page(&self, id: usize) -> Option<usize> {
        self.downloads.borrow().live.get(&id).map(|(page, _)| *page)
    }
    pub fn control(&self, id: usize, op: &str) -> Outcome<()> {
        let item = self
            .downloads
            .borrow()
            .live
            .get(&id)
            .map(|(_, op)| op.clone())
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
        // Never hold a RefCell borrow during a potentially reentrant COM call.
        let live = self.downloads.borrow().live.clone();
        let mut rows = self.downloads.borrow().history.clone();
        for (id, (_, op)) in live {
            let item = details(&op, id)
                .unwrap_or_else(|_| json!({"id":id,"name":"Download","status":"Unavailable"}));
            if matches!(
                item["status"].as_str(),
                Some("Complete" | "Canceled" | "Stopped" | "Unavailable")
            ) {
                let removed = {
                    let mut state = self.downloads.borrow_mut();
                    state.archive(id, item.clone());
                    state.live.remove(&id)
                };
                drop(removed);
            }
            rows.insert(id, item);
        }
        rows.into_values().collect()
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
        // WebView2 does not expose a pending Keep/Delete decision. All bytes received
        // without completion is the only visible sign of one.
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS if total > 0 && bytes >= total => "Received",
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => "Downloading",
        _ if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "Canceled",
        _ if resume.as_bool() && reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => {
            "Paused"
        }
        _ if resume.as_bool() => "Interrupted",
        _ => "Stopped",
    };
    let name = &name[..name.floor_char_boundary(512)];
    let path = &path[..path.floor_char_boundary(4096)];
    Ok(json!({"id":id,"name":name,"path":path,"bytes":bytes,"total":total,"status":status}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollback_in_reverse_order_even_after_failure() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut hooks = Hooks::default();
        for i in 0..4 {
            let log = log.clone();
            let closed = hooks.closing.clone();
            hooks.remove.push(Box::new(move || {
                assert!(closed.get());
                log.borrow_mut().push(i);
                if i == 2 {
                    return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                        -1,
                    )));
                }
                Ok(())
            }));
        }
        drop(hooks);
        assert_eq!(*log.borrow(), [3, 2, 1, 0]);
    }
    #[test]
    fn bounded_history() {
        let mut t = Transfers::default();
        for id in 0..100 {
            t.archive(id, json!(id));
        }
        assert_eq!(t.len(), 64);
        assert_eq!(t.history.keys().next(), Some(&36));
    }
}
