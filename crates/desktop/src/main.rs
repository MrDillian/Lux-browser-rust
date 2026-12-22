#![windows_subsystem = "windows"]
mod ipc;
use ipc::Command;
mod native;
mod updates;
use lux_core::{Policy, resolve, web_url};
use lux_filter::Rules;
use native::Services;
use serde_json::json;
use std::{error::Error, path::PathBuf, rc::Rc};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Window, WindowBuilder},
};
use wry::WebViewExtWindows;
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

type Outcome<T> = Result<T, Box<dyn Error>>;
type Proxy = EventLoopProxy<Action>;
#[derive(Debug)]
enum Action {
    Command(Command),
    Open(String),
    Filters(String),
    Blocked,
    Closed(usize),
    Refresh,
    Notice(String),
}

fn bounds(window: &Window, y: f64, height: Option<f64>) -> Rect {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    Rect {
        position: LogicalPosition::new(0., y).into(),
        size: LogicalSize::new(
            size.width.max(1.),
            height.unwrap_or(size.height - y).max(1.),
        )
        .into(),
    }
}

fn theme(dark: bool) -> wry::Theme {
    if dark {
        wry::Theme::Dark
    } else {
        wry::Theme::Light
    }
}
fn frame(dark: bool) -> tao::window::Theme {
    if dark {
        tao::window::Theme::Dark
    } else {
        tao::window::Theme::Light
    }
}
fn page(window: &Window, ctx: &mut WebContext, services: &Services, dark: bool) -> Outcome<Page> {
    let id = services.next_page.replace(services.next_page.get() + 1);
    let proxy = services.proxy.clone();
    let nav = proxy.clone();
    let rules = services.rules.clone();
    let view = WebViewBuilder::new_with_web_context(ctx)
        .with_theme(theme(dark))
        .with_devtools(false)
        // Wry's defaults also disable SmartScreen and allow autoplay without a gesture.
        .with_additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI")
        .with_visible(false)
        .with_initialization_script(include_str!("youtube.js"))
        .with_bounds(bounds(window, 94., None))
        .with_navigation_handler(move |raw| {
            let allow = web_url(&raw).is_ok_and(|url| rules.allows(&url));
            if !allow {
                let _ = nav.send_event(Action::Notice("Navigation blocked by Lux".into()));
            }
            allow
        })
        .with_on_page_load_handler(move |_, _| {
            let _ = proxy.send_event(Action::Refresh);
        })
        .build_as_child(window)?;
    let hooks = services.attach(&view, id)?;
    Ok(Page {
        id,
        _hooks: hooks,
        view,
    })
}

mod bookmarks;
use bookmarks::Bookmarks;

// Fields drop in declaration order. Remove handlers before Wry closes the controller.
struct Page {
    id: usize,
    _hooks: native::Hooks,
    view: WebView,
}
struct Browser {
    toolbar: WebView,
    tabs: Vec<Option<Page>>,
    active: usize,
    services: Services,
    panel: bool,
    filter_status: String,
    dark: bool,
    pref: PathBuf,
    ctx: WebContext,

    books: Bookmarks,
}

impl Browser {
    fn layout(&self, w: &Window) -> Outcome<()> {
        let full = self.tabs[self.active].is_none() || self.panel;
        for (i, page) in self.tabs.iter().enumerate() {
            if let Some(page) = page {
                page.view.set_visible(i == self.active && !full)?;
                if i == self.active {
                    page.view.set_bounds(bounds(w, 94., None))?;
                }
            }
        }
        self.toolbar
            .set_bounds(bounds(w, 0., (!full).then_some(94.)))?;
        Ok(())
    }
    fn script(&self, source: &str) -> Outcome<()> {
        if self.toolbar.url()? == "about:blank" {
            self.toolbar.evaluate_script(source)?;
        }
        Ok(())
    }
    fn update(&self) -> Outcome<()> {
        let current = self.tabs[self.active].as_ref();
        let urls = self
            .tabs
            .iter()
            .map(|t| {
                t.as_ref()
                    .map_or_else(String::new, |p| p.view.url().unwrap_or_default())
            })
            .collect::<Vec<_>>();
        let (back, forward) = match current {
            Some(p) => (
                p.view.can_go_back().unwrap_or(false),
                p.view.can_go_forward().unwrap_or(false),
            ),
            None => (false, false),
        };
        let downloads = if self.panel {
            self.services.snapshot()
        } else {
            vec![]
        };
        let state = json!({
            "filters":self.filter_status,"home":current.is_none(),"url":urls[self.active],"tabs":urls,"active":self.active,
            "books":self.books.urls,"dark":self.dark,"panel":self.panel,
            "blocked":self.services.blocked.get(),"count":self.services.downloads.borrow().len(),
            "running":self.services.downloads.borrow().running(),"downloads":downloads,
            "back":back,"forward":forward
        });
        self.script(&format!("window.render?.({state})"))
    }
    fn handle(&mut self, w: &Window, action: Action) -> Outcome<()> {
        use Command::*;
        let cmd = match action {
            Action::Filters(status) => {
                self.filter_status = status;
                return self.update();
            }
            Action::Open(raw) => {
                let url = web_url(&raw)?;
                if !self.services.rules.allows(&url) {
                    return Err("Blocked by your domain rules".into());
                }
                let content = page(w, &mut self.ctx, &self.services, self.dark)?;
                content.view.load_url(url.as_str())?;
                self.tabs.push(Some(content));
                self.active = self.tabs.len() - 1;
                self.panel = false;
                self.layout(w)?;
                return self.update();
            }
            Action::Command(cmd) => cmd,
            Action::Closed(id) => {
                let Some(i) = self
                    .tabs
                    .iter()
                    .position(|t| t.as_ref().is_some_and(|p| p.id == id))
                else {
                    return Ok(());
                };
                if self.tabs.len() == 1 {
                    self.tabs[0] = None;
                } else {
                    self.tabs.remove(i);
                    if i < self.active || self.active == self.tabs.len() {
                        self.active -= 1;
                    }
                }
                self.layout(w)?;
                return self.update();
            }
            Action::Blocked => {
                self.services.blocked_queued.set(false);
                return self.script(&format!(
                    "window.showBlocked?.({})",
                    self.services.blocked.get()
                ));
            }
            Action::Refresh => return self.update(),
            Action::Notice(msg) => return Err(msg.into()),
        };
        if self.panel
            && matches!(
                cmd,
                Select(_) | New | Home | Go(_) | Close(_) | Back | Forward | Reload
            )
        {
            self.panel = false;
            self.layout(w)?;
        }
        match cmd {
            Ready => {}
            Downloads => {
                self.panel = !self.panel;
                self.layout(w)?;
            }
            Poll => {
                let rows = self.services.snapshot();
                let running = self.services.downloads.borrow().running();
                let rows = if self.panel { rows } else { vec![] };
                return self.script(&format!("window.pollResult?.({running},{})", json!(rows)));
            }
            Theme => {
                let dark = !self.dark;
                std::fs::write(&self.pref, if dark { "dark" } else { "light" })?;
                self.dark = dark;
                w.set_theme(Some(frame(dark)));
                self.toolbar.set_theme(theme(dark))?;
                for t in self.tabs.iter().flatten() {
                    t.view.set_theme(theme(dark))?;
                }
            }
            Back | Forward | Reload | Star => {
                if let Some(tab) = &self.tabs[self.active] {
                    match cmd {
                        Back => tab.view.go_back()?,
                        Forward => tab.view.go_forward()?,
                        Reload => tab.view.reload()?,
                        Star => self.books.toggle(web_url(&tab.view.url()?)?.into())?,
                        _ => unreachable!(),
                    }
                }
            }
            Home => {
                self.tabs[self.active] = None;
                self.layout(w)?;
            }
            New => {
                self.tabs.push(None);
                self.active = self.tabs.len() - 1;
                self.layout(w)?;
            }
            Go(raw) => {
                let url = resolve(&raw)?;
                if !self.services.rules.allows(&url) {
                    return Err("Blocked by your domain rules".into());
                }
                if let Some(tab) = &self.tabs[self.active] {
                    tab.view.load_url(url.as_str())?;
                } else {
                    let content = page(w, &mut self.ctx, &self.services, self.dark)?;
                    content.view.load_url(url.as_str())?;
                    self.tabs[self.active] = Some(content);
                }
                self.layout(w)?;
                if let Some(tab) = &self.tabs[self.active] {
                    tab.view.focus()?;
                }
            }
            Pause(id) => self.services.control(id, "pause")?,
            Resume(id) => self.services.control(id, "resume")?,
            Cancel(id) => self.services.control(id, "cancel")?,
            Review(id) => {
                let owner = self.services.download_page(id);
                let i = self
                    .tabs
                    .iter()
                    .position(|t| t.as_ref().is_some_and(|p| Some(p.id) == owner))
                    .ok_or("The tab that started this download is closed")?;
                self.active = i;
                self.panel = false;
                self.layout(w)?;
                if let Some(tab) = &self.tabs[i] {
                    tab.view.focus()?;
                    native::show_downloads(&tab.view)?;
                }
            }
            Select(i) => {
                if i < self.tabs.len() {
                    self.active = i;
                    self.layout(w)?;
                }
            }
            Close(i) => {
                if i < self.tabs.len() && self.tabs.len() > 1 {
                    self.tabs.remove(i);
                    if i < self.active || self.active == self.tabs.len() {
                        self.active -= 1;
                    }
                    self.layout(w)?;
                }
            }
        }
        self.update()
    }
}

fn sun_icon() -> Outcome<tao::window::Icon> {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let (x, y) = (x as f32 - 31.5, y as f32 - 31.5);
            let r = x.hypot(y);
            let angle = y.atan2(x) * 8. / std::f32::consts::PI;
            let ray = angle.round() as i32;
            let length = if ray % 2 == 0 { 30. } else { 22. };
            let edge = length - (angle - angle.round()).abs() * 42.;
            let color = if r <= 13. || r <= edge {
                [255, 255, 255, 255]
            } else if r <= 32. {
                [48, 43, 87, 255]
            } else {
                [0, 0, 0, 0]
            };
            rgba.extend(color);
        }
    }
    Ok(tao::window::Icon::from_rgba(rgba, 64, 64)?)
}

fn main() -> Outcome<()> {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is missing")?)
        .join("Lux");
    std::fs::create_dir_all(&root)?;
    let list = root.join("hosts.txt");
    let text = if list.try_exists()? {
        String::from_utf8_lossy(&std::fs::read(list)?).into_owned()
    } else {
        String::new()
    };
    let (rules, mut warning) = match Rules::parse(&text) {
        Ok(r) => (Rc::new(r), None),
        Err(line) => (
            Rc::new(Rules::default()),
            Some(format!("Custom rules off: invalid hosts.txt line {line}")),
        ),
    };
    let pref = root.join("theme.txt");
    let dark = !std::fs::read_to_string(&pref).is_ok_and(|s| s.trim() == "light");
    let events = EventLoopBuilder::<Action>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Lux")
        .with_window_icon(Some(sun_icon()?))
        .with_theme(Some(frame(dark)))
        .with_inner_size(LogicalSize::new(1200., 800.))
        .with_min_inner_size(LogicalSize::new(620., 420.))
        .build(&events)?;
    let (books, books_warning) =
        Bookmarks::open(root.join("bookmarks.json"), events.create_proxy())?;
    if let Some(note) = books_warning {
        warning = Some(warning.map_or(note.clone(), |w| format!("{w}. {note}")));
    }
    let ctx = WebContext::new(Some(root.join("Web")));
    let mut ui = WebContext::new(Some(root.join("Toolbar")));
    let tx = events.create_proxy();
    let gate = ipc::Gate::new()?;
    let toolbar = WebViewBuilder::new_with_web_context(&mut ui)
        .with_html(gate.html())
        .with_download_started_handler(|_, _| false)
        .with_bounds(bounds(&window, 0., None))
        .with_theme(theme(dark))
        .with_background_color((15, 17, 25, 255))
        .with_devtools(false)
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false)
        .with_navigation_handler({
            // WebView2 represents NavigateToString as a data URL. Admit only the initial document.
            let initial = std::cell::Cell::new(true);
            move |s| {
                initial.replace(false) && (s.starts_with("data:text/html;") || s == "about:blank")
            }
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            let Some(cmd) = gate.accept(&req.uri().to_string(), req.body()) else {
                return;
            };
            let ready = cmd == Command::Ready;
            let _ = tx.send_event(Action::Command(cmd));
            if ready && let Some(message) = &warning {
                let _ = tx.send_event(Action::Notice(message.clone()));
            }
        })
        .build_as_child(&window)?;
    native::restrict(&toolbar, true)?;
    let (network, filter_status) = updates::start(&root, events.create_proxy())?;
    let services = Services {
        rules,
        proxy: events.create_proxy(),
        network,
        blocked: Default::default(),
        blocked_queued: Default::default(),
        next_page: Default::default(),
        downloads: Default::default(),
    };

    let mut browser = Browser {
        toolbar,
        tabs: vec![None],
        active: 0,
        ctx,
        panel: false,
        filter_status,
        pref,
        dark,
        books,
        services,
    };
    if let Some(raw) = std::env::args().nth(1)
        && let Ok(url) = web_url(&raw)
    {
        browser
            .services
            .proxy
            .send_event(Action::Command(Command::Go(url.into())))?;
    }
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let result = match event {
            // Also reached on WM_ENDSESSION, where CloseRequested never fires.
            Event::LoopDestroyed => {
                browser.books.finish();
                return;
            }
            // Tao still dispatches buffered events after Exit is requested.
            _ if browser.tabs.is_empty() => return,
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                browser.tabs.clear();
                browser.books.finish();
                *flow = ControlFlow::Exit;
                return;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => browser.layout(&window),
            Event::UserEvent(action) => browser.handle(&window, action),
            _ => return,
        };
        if let Err(e) = result {
            let _ = browser.script(&format!("window.notice?.({})", json!(e.to_string())));
        }
    })
}
