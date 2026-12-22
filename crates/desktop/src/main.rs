#![windows_subsystem = "windows"]
use lux_core::{Policy, resolve, web_url};
use lux_filter::Rules;
use serde_json::json;
use std::{error::Error, path::PathBuf, rc::Rc};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Window, WindowBuilder},
};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

type Outcome<T> = Result<T, Box<dyn Error>>;
type Proxy = EventLoopProxy<Action>;
#[derive(Debug)]
enum Action {
    Command(String),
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

fn page(
    window: &Window,
    ctx: &mut WebContext,
    proxy: Proxy,
    rules: Rc<Rules>,
) -> wry::Result<WebView> {
    let nav = proxy.clone();

    WebViewBuilder::new_with_web_context(ctx)
        .with_visible(false)
        .with_bounds(bounds(window, 94., None))
        .with_navigation_handler(move |raw| {
            let allow = web_url(&raw).is_ok_and(|url| rules.allows(&url));
            if !allow {
                let _ = nav.send_event(Action::Notice("Navigation blocked by Lux".into()));
            }
            allow
        })
        // A background page must never be able to redirect the selected tab.
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_on_page_load_handler(move |_, _| {
            let _ = proxy.send_event(Action::Refresh);
        })
        .build_as_child(window)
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
    rules: Rc<Rules>,
    ctx: WebContext,
    proxy: Proxy,
    books: Bookmarks,
}

impl Browser {
    fn layout(&self, w: &Window) -> Outcome<()> {
        let home = self.tabs[self.active].home;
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
            "home":tab.home,"url":urls[self.active],"tabs":urls,"active":self.active,
            "books":self.books.urls,
            "back": !tab.home && tab.view.can_go_back()?,
            "forward": !tab.home && tab.view.can_go_forward()?
        });
        self.toolbar
            .evaluate_script(&format!("window.render?.({state})"))?;
        Ok(())
    }
    fn handle(&mut self, w: &Window, action: Action) -> Outcome<()> {
        match action {
            Action::Command(cmd) => {
                let tab = &mut self.tabs[self.active];
                match cmd.as_str() {
                    "back" => tab.view.go_back()?,
                    "forward" => tab.view.go_forward()?,
                    "reload" => tab.view.reload()?,
                    "home" => {
                        tab.home = true;
                        self.layout(w)?;
                    }
                    "new" => {
                        let view = page(w, &mut self.ctx, self.proxy.clone(), self.rules.clone())?;
                        self.tabs.push(Tab { view, home: true });
                        self.active = self.tabs.len() - 1;
                        self.layout(w)?;
                    }
                    "star" if !tab.home => self.books.toggle(web_url(&tab.view.url()?)?.into())?,
                    _ => {
                        if let Some(raw) = cmd.strip_prefix("go ") {
                            let url = resolve(raw)?;
                            if !self.rules.allows(&url) {
                                return Err("Blocked by your domain rules".into());
                            }
                            tab.view.load_url(url.as_str())?;
                            tab.home = false;
                            self.layout(w)?;
                            self.tabs[self.active].view.focus()?;
                        } else if let Some((kind, idx)) = cmd.split_once(' ') {
                            let i = idx.parse::<usize>()?;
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
            Action::Refresh => {}
            Action::Notice(msg) => return Err(msg.into()),
        }
        self.update()
    }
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
            Some(format!("Filters off: invalid hosts.txt line {line}")),
        ),
    };
    let events = EventLoopBuilder::<Action>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Lux")
        .with_inner_size(LogicalSize::new(1200., 800.))
        .with_min_inner_size(LogicalSize::new(620., 420.))
        .build(&events)?;
    let mut ctx = WebContext::new(Some(root.join("Web")));
    let mut ui = WebContext::new(Some(root.join("Toolbar")));
    let tx = events.create_proxy();
    let toolbar = WebViewBuilder::new_with_web_context(&mut ui)
        .with_html(include_str!("toolbar.html"))
        .with_bounds(bounds(&window, 0., None))
        .with_background_color((246, 247, 241, 255))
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
    let content = page(&window, &mut ctx, events.create_proxy(), rules.clone())?;
    let mut browser = Browser {
        toolbar,
        tabs: vec![Tab {
            view: content,
            home: true,
        }],
        active: 0,
        ctx,
        proxy: events.create_proxy(),
        books: Bookmarks::open(root.join("bookmarks.json"), events.create_proxy())?,
        rules,
    };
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
