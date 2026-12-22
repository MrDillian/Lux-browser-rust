#![windows_subsystem = "windows"]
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
    Command(String),
    Open(String),
    Filters(String),
    Blocked,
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
fn page(
    window: &Window,
    ctx: &mut WebContext,
    services: &Services,
    dark: bool,
) -> Outcome<WebView> {
    let proxy = services.proxy.clone();
    let nav = proxy.clone();
    let rules = services.rules.clone();
    let view = WebViewBuilder::new_with_web_context(ctx)
        .with_theme(theme(dark))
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
    services.attach(&view)?;
    Ok(view)
}

mod bookmarks;
use bookmarks::Bookmarks;

struct Tab {
    view: WebView,
    home: bool,
}
struct Browser {
    toolbar: WebView,
    tabs: Vec<Tab>,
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
        let home = self.tabs[self.active].home || self.panel;
        for (i, t) in self.tabs.iter().enumerate() {
            t.view.set_visible(i == self.active && !home)?;
        }
        self.toolbar
            .set_bounds(bounds(w, 0., (!home).then_some(94.)))?;
        self.tabs[self.active]
            .view
            .set_bounds(bounds(w, 94., None))?;
        Ok(())
    }
    fn update(&self) -> Outcome<()> {
        let tab = &self.tabs[self.active];
        let urls = self
            .tabs
            .iter()
            .map(|t| {
                if t.home {
                    Ok(String::new())
                } else {
                    t.view.url()
                }
            })
            .collect::<wry::Result<Vec<_>>>()?;
        let state = json!({
            "filters":self.filter_status,"home":tab.home,"url":urls[self.active],"tabs":urls,"active":self.active,
            "books":self.books.urls,"dark":self.dark,"panel":self.panel,
            "blocked":self.services.blocked.get(),"count":self.services.downloads.borrow().len(),
            "downloads":if self.panel {self.services.snapshot()} else {vec![]},
            "back": !tab.home && tab.view.can_go_back()?,
            "forward": !tab.home && tab.view.can_go_forward()?
        });
        self.toolbar
            .evaluate_script(&format!("window.render?.({state})"))?;
        Ok(())
    }
    fn handle(&mut self, w: &Window, action: Action) -> Outcome<()> {
        match action {
            Action::Filters(status) => self.filter_status = status,
            Action::Open(raw) => {
                let url = web_url(&raw)?;
                if !self.services.rules.allows(&url) {
                    return Err("Blocked by your domain rules".into());
                }
                let view = page(w, &mut self.ctx, &self.services, self.dark)?;
                view.load_url(url.as_str())?;
                self.tabs.push(Tab { view, home: false });
                self.active = self.tabs.len() - 1;
                self.panel = false;
                self.layout(w)?;
            }
            Action::Command(cmd) => {
                if self.panel
                    && matches!(
                        cmd.split_whitespace().next(),
                        Some(
                            "select"
                                | "new"
                                | "home"
                                | "go"
                                | "close"
                                | "back"
                                | "forward"
                                | "reload"
                        )
                    )
                {
                    self.panel = false;
                    self.layout(w)?;
                }
                let tab = &mut self.tabs[self.active];
                match cmd.as_str() {
                    "downloads" => {
                        self.panel = !self.panel;
                        self.layout(w)?;
                    }
                    "poll" => {
                        if self.panel {
                            self.toolbar.evaluate_script(&format!(
                                "window.transfers?.({})",
                                json!(self.services.snapshot())
                            ))?;
                        }
                        return Ok(());
                    }
                    "theme" => {
                        let dark = !self.dark;
                        std::fs::write(&self.pref, if dark { "dark" } else { "light" })?;
                        self.dark = dark;
                        w.set_theme(Some(frame(dark)));
                        self.toolbar.set_theme(theme(dark))?;
                        for t in &self.tabs {
                            t.view.set_theme(theme(dark))?;
                        }
                    }
                    "back" => tab.view.go_back()?,
                    "forward" => tab.view.go_forward()?,
                    "reload" => tab.view.reload()?,
                    "home" => {
                        tab.home = true;
                        self.layout(w)?;
                    }
                    "new" => {
                        let view = page(w, &mut self.ctx, &self.services, self.dark)?;
                        self.tabs.push(Tab { view, home: true });
                        self.active = self.tabs.len() - 1;
                        self.layout(w)?;
                    }
                    "star" if !tab.home => self.books.toggle(web_url(&tab.view.url()?)?.into())?,
                    _ => {
                        if let Some(raw) = cmd.strip_prefix("go ") {
                            let url = resolve(raw)?;
                            if !self.services.rules.allows(&url) {
                                return Err("Blocked by your domain rules".into());
                            }
                            tab.view.load_url(url.as_str())?;
                            tab.home = false;
                            self.layout(w)?;
                            self.tabs[self.active].view.focus()?;
                        } else if let Some((kind, idx)) = cmd.split_once(' ') {
                            let i = idx.parse::<usize>()?;
                            if matches!(kind, "pause" | "resume" | "cancel") {
                                self.services.control(i, kind)?;
                                return self.update();
                            }
                            if i >= self.tabs.len() {
                                return Ok(());
                            }
                            match kind {
                                "select" => self.active = i,
                                "close" if self.tabs.len() > 1 => {
                                    self.tabs.remove(i);
                                    if i < self.active || self.active == self.tabs.len() {
                                        self.active -= 1;
                                    }
                                }
                                _ => return Ok(()),
                            }
                            self.layout(w)?;
                        }
                    }
                }
            }
            Action::Blocked => {
                self.toolbar.evaluate_script(&format!(
                    "window.showBlocked?.({})",
                    self.services.blocked.get()
                ))?;
                return Ok(());
            }
            Action::Refresh => {}
            Action::Notice(msg) => return Err(msg.into()),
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
        std::fs::read_to_string(list)?
    } else {
        String::new()
    };
    let (rules, warning) = match Rules::parse(&text) {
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
    let mut ctx = WebContext::new(Some(root.join("Web")));
    let mut ui = WebContext::new(Some(root.join("Toolbar")));
    let tx = events.create_proxy();
    let toolbar = WebViewBuilder::new_with_web_context(&mut ui)
        .with_html(include_str!("toolbar.html"))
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
            let cmd = req.into_body();
            let ready = cmd == "ready";
            let _ = tx.send_event(Action::Command(cmd));
            if ready && let Some(message) = &warning {
                let _ = tx.send_event(Action::Notice(message.clone()));
            }
        })
        .build_as_child(&window)?;
    let (network, filter_status) = updates::start(&root, events.create_proxy())?;
    let services = Services {
        rules,
        proxy: events.create_proxy(),
        network,
        blocked: Default::default(),
        downloads: Default::default(),
    };
    let content = page(&window, &mut ctx, &services, dark)?;
    let mut browser = Browser {
        toolbar,
        tabs: vec![Tab {
            view: content,
            home: true,
        }],
        active: 0,
        ctx,
        panel: false,
        filter_status,
        pref,
        dark,
        books: Bookmarks::open(root.join("bookmarks.json"), events.create_proxy())?,
        services,
    };
    if let Some(raw) = std::env::args().nth(1)
        && let Ok(url) = web_url(&raw)
    {
        browser
            .services
            .proxy
            .send_event(Action::Command(format!("go {url}")))?;
    }
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let result = match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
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
            let _ = browser
                .toolbar
                .evaluate_script(&format!("window.notice?.({})", json!(e.to_string())));
        }
    })
}
