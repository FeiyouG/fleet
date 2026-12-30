use super::keys::{Action, Key, Keymap, MenuItem, Resolution, RowKind};
use super::notify::Notifier;
use super::popups::{self, Popup};
use super::tabs::{self, Tab};
use super::util;
use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyEventKind};
use crossterm::{execute, terminal};
use fleet_core::address::Address;
use fleet_core::agents::{Choices, SendMsg, CHOICES_TTL};
use fleet_core::cmd;
use fleet_core::model::Fleet;
use fleet_core::server::{self, api::Refresh as ServerRefresh, client as server_client};
use fleet_core::views::{StatusFilter, ViewPrefs};
use fleet_core::{tmux, Config, Engine};
use futures::StreamExt;
use ratatui::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::mpsc;

pub struct App {
    pub cfg: Config,
    pub engine: Arc<Engine>,
    pub keymap: Keymap,
    pub fleet: Fleet,
    pub tab: Tab,
    pub tabs: tabs::TabStates,
    pub pending: Vec<Key>,
    pub menu: Option<Vec<MenuItem>>,
    pub popup: Option<Popup>,
    pub status_line: Option<(String, bool)>,
    pub show_detail: bool,
    /// Group, sort, status filter and folds per view: this TUI's own (spec: views,
    /// "Client-owned view settings"), saved in `<state dir>/tui.json`. Project order and pins
    /// are fleet state and come with the snapshot (`fleet.projects`).
    pub views: fleet_core::views::Views,
    pub loading: bool,
    pub quit: bool,
    /// mtime of this process's binary at startup; the header warns when a newer one lands.
    pub started_exe: Option<std::time::SystemTime>,
    notifier: Notifier,
    tx: mpsc::UnboundedSender<Msg>,
    /// Modes/models per (adapter, directory), loaded in the background when a popup needs
    /// them, with the time they arrived. `Err` = discovery failed (shown in the popup, and
    /// retried the next time a popup asks).
    pub choices: HashMap<ChoicesKey, (Instant, std::result::Result<Choices, String>)>,
    /// Keys being loaded right now (no duplicate discovery while one runs).
    choices_loading: HashSet<ChoicesKey>,
    /// Machines already shown once (new ones start unfolded).
    seen_machines: HashSet<String>,
    /// Where snapshots come from right now (footer word, detach target).
    pub server: ServerLink,
}

/// How the TUI is connected to a fleet server.
#[derive(Clone, Default)]
pub enum ServerLink {
    /// No server: this process snapshots by itself.
    #[default]
    None,
    /// Reading from this server.
    Attached(server_client::Client),
    /// The server went away; trying again.
    Reconnecting,
}

impl ServerLink {
    pub fn footer_word(&self) -> Option<&'static str> {
        match self {
            ServerLink::None => Some("no server"),
            ServerLink::Attached(_) => Some("attached"),
            ServerLink::Reconnecting => Some("reconnecting"),
        }
    }
}

/// How `tui::run` finds its server.
#[derive(Clone, Default)]
pub struct ServerOpt {
    /// `--server` / `$FLEET_SERVER`: that server or an error, never in-process.
    pub explicit: Option<String>,
    /// `--config`, passed on to a forked server.
    pub config_path: Option<PathBuf>,
}

/// `(adapter name, directory)`: what a mode/model list depends on.
pub type ChoicesKey = (String, PathBuf);

pub enum Msg {
    Snapshot(Fleet),
    Status(String, bool),
    Choices(ChoicesKey, std::result::Result<Choices, String>),
    /// Suspend the TUI, run the closure (blocking, owns the terminal), then resume.
    Suspend(Box<dyn FnOnce() -> Result<()> + Send>),
    /// A close plan computed in the background (git reads): open its confirm popup.
    ClosePlan(Box<cmd::close::ClosePlan>),
    /// A gc plan computed in the background: open the gc popup.
    GcPlan(cmd::gc::GcPlan),
    /// A `fleet close <address>` plan computed in the background.
    AddrClosePlan(Box<cmd::close_addr::AddrPlan>),
    /// The link to the fleet server changed.
    Server(ServerLink),
    /// A launch failed (what failed, what was undone, how to retry): a popup that stays.
    LaunchFailed(String),
}

pub async fn run(cfg: Config, project: Option<String>, server_opt: ServerOpt) -> Result<()> {
    let keymap = Keymap::from_config(&cfg, project.as_deref().and_then(|p| cfg.project(p)));
    for e in &keymap.overrides_errors {
        eprintln!("fleet: {e}");
    }
    // An explicit server that does not answer is an error before the terminal is touched.
    if server_opt.explicit.is_some() {
        server_client::connect_strict(server_opt.explicit.as_deref()).await?;
    }
    let engine = Arc::new(Engine::new(cfg.clone()));
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();

    // Background refresh: read from the fleet server (forking one when none runs, like
    // `tmux` forks its server), else snapshot in-process as before.
    {
        let engine = engine.clone();
        let tx = tx.clone();
        let cfg = cfg.clone();
        tokio::spawn(async move {
            feed(engine, cfg, server_opt, tx).await;
        });
    }

    let (client, views_error) =
        fleet_core::views::load_client(&fleet_core::views::tui_path(), &fleet_core::views::path());
    let startup_popup = if cfg.warnings.is_empty() && keymap.overrides_errors.is_empty() {
        None
    } else {
        let mut ws = cfg.warnings.clone();
        ws.extend(keymap.overrides_errors.iter().cloned());
        Some(Popup::ConfigWarnings(ws))
    };
    let mut app = App {
        notifier: Notifier::new(cfg.defaults.notify),
        cfg,
        engine,
        keymap,
        fleet: Fleet::default(),
        tab: Tab::Tasks,
        tabs: {
            let mut t = tabs::TabStates {
                // `--project` wins over the remembered scope.
                project: project.or(client.project.clone()),
                ..Default::default()
            };
            t.unfold_providers();
            t
        },
        pending: vec![],
        menu: None,
        popup: None,
        status_line: None,
        show_detail: true,
        views: client.views,
        loading: true,
        quit: false,
        started_exe: util::exe_mtime(),
        tx,
        choices: HashMap::new(),
        choices_loading: HashSet::new(),
        seen_machines: HashSet::new(),
        server: ServerLink::None,
    };
    app.popup = startup_popup;
    if let Some(e) = views_error {
        app.set_status(e, true);
    }

    let mut term = enter()?;
    let mut events = EventStream::new();
    let res = loop {
        term.draw(|f| tabs::draw(f, &mut app))?;
        tokio::select! {
            ev = events.next() => {
                match ev {
                    Some(Ok(Event::Key(k))) if k.kind != KeyEventKind::Release => {
                        if let Err(e) = app.on_key(Key::from_event(&k), &k).await { app.set_status(format!("{e:#}"), true); }
                    }
                    // Bracketed paste: the whole clipboard in one event. Without it a paste
                    // arrives as keystrokes and every newline is an Enter, which the start
                    // popup's name field and the message popup both treat as "submit/next".
                    Some(Ok(Event::Paste(text))) => app.on_paste(text),
                    Some(Ok(Event::Resize(..))) => {}
                    Some(Err(e)) => break Err(e.into()),
                    None => break Ok(()),
                    _ => {}
                }
            }
            msg = rx.recv() => {
                match msg {
                    Some(Msg::Snapshot(f)) => { app.notifier.observe(&f); app.unfold_new_machines(&f); app.fleet = f; app.loading = false; }
                    Some(Msg::Status(s, err)) => app.set_status(s, err),
                    Some(Msg::ClosePlan(p)) => { app.status_line = None; app.popup = Some(Popup::close(p)); }
                    Some(Msg::GcPlan(p)) => { app.status_line = None; app.popup = Some(Popup::gc(p)); }
                    Some(Msg::AddrClosePlan(p)) => { app.status_line = None; app.popup = Some(Popup::CloseAddr(p)); }
                    Some(Msg::Server(link)) => app.server = link,
                    Some(Msg::LaunchFailed(text)) => { app.status_line = None; app.popup = Some(Popup::LaunchFailed(text)); }
                    Some(Msg::Choices(key, c)) => {
                        app.choices_loading.remove(&key);
                        app.choices.insert(key, (Instant::now(), c));
                    }
                    Some(Msg::Suspend(work)) => {
                        leave(&mut term)?;
                        let r = work();
                        term = enter()?;
                        if let Err(e) = r { app.set_status(format!("{e:#}"), true); }
                        app.request_refresh();
                    }
                    None => break Ok(()),
                }
            }
        }
        if app.quit {
            break Ok(());
        }
    };
    leave(&mut term)?;
    res
}

/// The background snapshot source. Server first: connect, or fork one and connect; then pull
/// the lists a `changed` event names (the rest is unchanged, see `Client::fleet_with`) until
/// the stream ends, then reconnect. Without a
/// server (disabled, `FLEET_NO_SERVER`, fork failed) snapshot in-process at the configured
/// interval, retrying the server now and then.
async fn feed(engine: Arc<Engine>, cfg: Config, opt: ServerOpt, tx: mpsc::UnboundedSender<Msg>) {
    let explicit = opt.explicit.clone();
    let config = opt
        .config_path
        .clone()
        .unwrap_or_else(fleet_core::config::config_path);
    let mut uses_server = cfg.server.enabled && std::env::var_os("FLEET_NO_SERVER").is_none();
    let every = Duration::from_secs(cfg.defaults.refresh_secs.max(1));
    let mut forked = false;
    let mut was_attached = false;
    loop {
        let client = if explicit.is_some() {
            server_client::connect(explicit.as_deref(), None).await
        } else if uses_server {
            match server_client::connect(None, Some(&config)).await {
                Some(c) => Some(c),
                None if cfg.server.auto_start && !forked => {
                    forked = true;
                    match server::fork(
                        opt.config_path.as_deref(),
                        server::StartedBy::Tui {
                            pid: std::process::id(),
                        },
                        Some(Duration::from_secs(cfg.server.exit_unattached_secs.max(1))),
                        None,
                    ) {
                        Ok(_) => {
                            let mut c = None;
                            for _ in 0..20 {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                                if let Some(x) = server_client::connect(None, Some(&config)).await {
                                    c = Some(x);
                                    break;
                                }
                            }
                            c
                        }
                        Err(e) => {
                            let _ = tx.send(Msg::Status(format!("fleet server: {e:#}"), true));
                            None
                        }
                    }
                }
                None => None,
            }
        } else {
            None
        };

        match client {
            Some(c) => {
                was_attached = true;
                if tx
                    .send(Msg::Server(ServerLink::Attached(c.clone())))
                    .is_err()
                {
                    return;
                }
                // Attach first so the server ticks at the attached rate, then read.
                let events = c.events().await;
                match c.fleet().await {
                    Ok(f) => {
                        if tx.send(Msg::Snapshot(f)).is_err() {
                            return;
                        }
                    }
                    // A server that answers health but not the snapshot (it speaks another
                    // `Fleet` shape, or never finished a tick): stop using it for this session
                    // instead of reconnecting to it forever with an empty table.
                    Err(e) if explicit.is_none() => {
                        let _ = tx.send(Msg::Status(
                            format!("fleet server: {e:#}; reading in-process"),
                            true,
                        ));
                        uses_server = false;
                        was_attached = false;
                        continue;
                    }
                    Err(_) => {}
                }
                if let Ok(mut events) = events {
                    while let Some(server::Event::Changed { resources, .. }) = events.next().await {
                        match c.fleet_with(&resources).await {
                            Ok(f) => {
                                if tx.send(Msg::Snapshot(f)).is_err() {
                                    return;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
                // Stream ended: the server is gone or restarting.
                if tx.send(Msg::Server(ServerLink::Reconnecting)).is_err() {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            None => {
                if explicit.is_some() {
                    // The user named a server: never snapshot in-process, keep trying.
                    let _ = tx.send(Msg::Server(ServerLink::Reconnecting));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                let link = if was_attached {
                    ServerLink::Reconnecting
                } else {
                    ServerLink::None
                };
                if tx.send(Msg::Server(link)).is_err() {
                    return;
                }
                let f = engine.snapshot(false).await;
                if tx.send(Msg::Snapshot(f)).is_err() {
                    return;
                }
                tokio::time::sleep(every).await;
            }
        }
    }
}

/// Ask for a new snapshot after `r`, `R` or an action. Attached: the server drops the named
/// caches and ticks, and the result arrives with the next `changed` event (returns true).
/// Otherwise refresh this process's Engine and snapshot here (returns false). Snapshotting
/// with the TUI's own Engine while attached would show its cold caches (no reviews, no
/// merged lookups) until the server's next tick overwrote them.
async fn refresh_now(
    link: &ServerLink,
    engine: &Engine,
    tx: &mpsc::UnboundedSender<Msg>,
    r: ServerRefresh,
) -> bool {
    if let ServerLink::Attached(c) = link {
        if c.refresh(r).await.is_ok() {
            return true;
        }
    }
    if r.machines {
        engine.refresh_machines().await;
    }
    if r.reviews {
        engine.refresh_reviews().await;
    }
    let _ = tx.send(Msg::Snapshot(engine.snapshot(false).await));
    false
}

type Term = Terminal<CrosstermBackend<std::io::Stdout>>;

fn enter() -> Result<Term> {
    terminal::enable_raw_mode()?;
    let mut out = std::io::stdout();
    execute!(
        out,
        terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture,
        crossterm::event::EnableBracketedPaste
    )?;
    let term = Terminal::new(CrosstermBackend::new(out))?;
    Ok(term)
}

fn leave(term: &mut Term) -> Result<()> {
    terminal::disable_raw_mode()?;
    execute!(
        term.backend_mut(),
        crossterm::event::DisableBracketedPaste,
        crossterm::event::DisableMouseCapture,
        terminal::LeaveAlternateScreen
    )?;
    term.show_cursor()?;
    Ok(())
}

impl App {
    pub fn set_status(&mut self, s: String, err: bool) {
        self.status_line = Some((s, err));
    }

    /// The organise settings of a tab.
    pub fn prefs(&self, tab: Tab) -> &ViewPrefs {
        self.views
            .view(tabs::view_name(tab))
            .unwrap_or(&self.views.agents)
    }

    /// Change the current tab's settings. They are this TUI's own: saved in its state file,
    /// never sent anywhere, so other clients are unaffected.
    pub fn update_prefs(&mut self, f: impl FnOnce(&mut ViewPrefs)) {
        let name = tabs::view_name(self.tab);
        self.keep_selection(|app| {
            if let Some(p) = app.views.view_mut(name) {
                f(p);
            }
        });
        self.save_client_state();
    }

    /// Save what this TUI remembers (views and project scope). Best effort: a failure is
    /// shown, the screen keeps the change.
    pub fn save_client_state(&mut self) {
        let s = fleet_core::views::ClientState {
            views: fleet_core::views::Views {
                projects: Default::default(),
                ..self.views.clone()
            },
            project: self.tabs.project.clone(),
            machine: None,
        };
        if let Err(e) = fleet_core::views::save_client(&fleet_core::views::tui_path(), &s) {
            self.set_status(format!("views: {e:#}"), true);
        }
    }

    /// Change the project order or pins: fleet state, written to the registry and seen by
    /// every client after the next tick. The cursor stays on its row.
    pub fn update_projects(&mut self, f: impl FnOnce(&mut fleet_core::views::Projects)) {
        self.keep_selection(|app| {
            let mut p = app.fleet.projects.clone();
            f(&mut p);
            match fleet_core::registry::Registry::open().and_then(|mut r| r.set_project_order(&p)) {
                Ok(()) => app.fleet.projects = p,
                Err(e) => app.set_status(format!("project order: {e:#}"), true),
            }
        });
        self.request_refresh();
    }

    /// Run `f`, which may reorder, filter or fold the rows, then put the cursor back on the
    /// row it was on (by key), or on the last row when that one is gone.
    pub fn keep_selection(&mut self, f: impl FnOnce(&mut Self)) {
        let key = tabs::selected(self).map(|n| n.key);
        f(self);
        let ns = tabs::nodes(self);
        let st = self.tabs.state_mut(self.tab);
        st.selected = tabs::reselect(&ns, key.as_ref(), st.selected);
    }

    /// A paste goes to the open popup's text field; outside a popup it means nothing.
    pub fn on_paste(&mut self, text: String) {
        if let Some(p) = self.popup.take() {
            self.popup = Some(popups::paste(p, &text));
        }
    }

    /// Load the modes/models `adapter` offers in `dir` unless a fresh answer is already here.
    /// A failed load, or one older than [`CHOICES_TTL`], is loaded again; the old answer
    /// stays on screen until the new one arrives.
    pub fn want_choices(&mut self, adapter: &str, dir: PathBuf) {
        let key: ChoicesKey = (adapter.to_string(), dir);
        if !choices_stale(self.choices.get(&key), Instant::now())
            || !self.choices_loading.insert(key.clone())
        {
            return;
        }
        let engine = self.engine.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let r = match engine.agent_adapter(&key.0) {
                Some(a) => a.choices(&key.1).await.map_err(|e| format!("{e:#}")),
                None => Err(format!("agent `{}` is not enabled", key.0)),
            };
            let _ = tx.send(Msg::Choices(key, r));
        });
    }

    /// Loaded choices for `(adapter, dir)`: `None` = still loading.
    pub fn choices_for(
        &self,
        adapter: &str,
        dir: &std::path::Path,
    ) -> Option<&std::result::Result<Choices, String>> {
        self.choices
            .get(&(adapter.to_string(), dir.to_path_buf()))
            .map(|(_, c)| c)
    }

    pub fn request_refresh(&self) {
        let (link, engine, tx) = (self.server.clone(), self.engine.clone(), self.tx.clone());
        tokio::spawn(async move {
            refresh_now(&link, &engine, &tx, ServerRefresh::default()).await;
        });
    }

    fn spawn<F>(&self, label: &'static str, fut: F)
    where
        F: std::future::Future<Output = Result<String>> + Send + 'static,
    {
        let (link, engine, tx) = (self.server.clone(), self.engine.clone(), self.tx.clone());
        tokio::spawn(async move {
            let _ = tx.send(Msg::Status(format!("{label}…"), false));
            match fut.await {
                Ok(s) => {
                    let _ = tx.send(Msg::Status(s, false));
                }
                Err(e) => {
                    // A failed launch is several lines and must stay until read.
                    let msg = match e.downcast_ref::<cmd::launch::LaunchFailed>() {
                        Some(lf) => Msg::LaunchFailed(lf.to_string()),
                        None => Msg::Status(format!("{label}: {e:#}"), true),
                    };
                    let _ = tx.send(msg);
                }
            }
            // The action may have changed a machine too; ask for both the list and a tick.
            let r = ServerRefresh {
                machines: true,
                reviews: false,
            };
            refresh_now(&link, &engine, &tx, r).await;
        });
    }

    async fn on_key(&mut self, key: Key, raw: &crossterm::event::KeyEvent) -> Result<()> {
        self.status_line = None;
        // Popups own the keyboard.
        if let Some(p) = self.popup.take() {
            match popups::handle(p, raw, self) {
                popups::Outcome::Keep(p) => self.popup = Some(p),
                popups::Outcome::Close => {}
                popups::Outcome::Submit(cmd) => self.run_popup_cmd(cmd).await?,
            }
            return Ok(());
        }
        if key.code == crossterm::event::KeyCode::Esc {
            self.pending.clear();
            self.menu = None;
            self.tabs.state_mut(self.tab).filter.clear();
            return Ok(());
        }
        self.pending.push(key);
        let kind = self.row_kind();
        match self.keymap.resolve(&self.pending, kind) {
            Resolution::Exact(a) => {
                self.pending.clear();
                self.menu = None;
                self.act(a).await?;
            }
            Resolution::Prefix(menu) => self.menu = Some(menu),
            Resolution::None => {
                self.pending.clear();
                self.menu = None;
            }
        }
        Ok(())
    }

    fn act(
        &mut self,
        a: Action,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + '_>> {
        Box::pin(self.act_inner(a))
    }

    async fn act_inner(&mut self, a: Action) -> Result<()> {
        use Action::*;
        // On a task, workspace or tracked agent row the verbs mean what the CLI's do.
        if let Some(addr) = tabs::selected(self).and_then(|n| n.address()) {
            if self.act_on_address(&a, addr).await? {
                return Ok(());
            }
        } else if matches!(a, TaskAddAgent | TaskRestart | TaskModel | TaskEdit) {
            self.set_status("not a task row".into(), true);
            return Ok(());
        }
        let count = self.row_count();
        let st = self.tabs.state_mut(self.tab);
        match a {
            Quit => self.quit = true,
            Detach => {
                if let ServerLink::Attached(c) = &self.server {
                    if let Err(e) = c.persist().await {
                        return Err(e.context("detach: keep the server"));
                    }
                }
                self.quit = true;
            }
            Help => self.popup = Some(Popup::help(self)),
            Refresh => self.request_refresh(),
            RefreshReviews => {
                let (link, engine, tx) =
                    (self.server.clone(), self.engine.clone(), self.tx.clone());
                self.set_status("refreshing reviews…".into(), false);
                tokio::spawn(async move {
                    let r = ServerRefresh {
                        reviews: true,
                        machines: false,
                    };
                    let done = if refresh_now(&link, &engine, &tx, r).await {
                        "reviews: the fleet server is asking the forge"
                    } else {
                        "reviews refreshed"
                    };
                    let _ = tx.send(Msg::Status(done.into(), false));
                });
            }
            Filter => self.popup = Some(Popup::filter(st.filter.clone())),
            Command => self.popup = Some(Popup::command()),
            Inspect => self.show_detail = !self.show_detail,
            Up => st.up(1),
            Down => st.down(1, count),
            Top => st.selected = 0,
            Bottom => st.selected = count.saturating_sub(1),
            PageUp => st.up(10),
            PageDown => st.down(10, count),
            Tab1 => self.tab = Tab::Tasks,
            Tab2 => self.tab = Tab::Agents,
            Tab3 => self.tab = Tab::Machines,
            Tab4 => self.tab = Tab::Reviews,
            NextTab => self.tab = self.tab.next(),
            PrevTab => self.tab = self.tab.prev(),
            Collapse => tabs::collapse(self),
            Expand => tabs::expand(self),
            FoldAll => tabs::fold_all(self),
            UnfoldAll => tabs::unfold_all(self),
            ProjectNext => self.cycle_project(1),
            ProjectPrev => self.cycle_project(-1),
            Sort => {
                self.update_prefs(|p| p.sort = p.sort.next());
                let s = self.prefs(self.tab).sort.label();
                self.set_status(format!("sort: {s}"), false);
            }
            ViewGroup => {
                self.update_prefs(|p| p.group = p.group.next());
                let g = self.prefs(self.tab).group.label();
                self.set_status(format!("group: {g}"), false);
            }
            ViewStatus | StatusNext => self.cycle_status(1),
            StatusPrev => self.cycle_status(-1),
            TaskScopeNext => self.cycle_task(1),
            TaskScopePrev => self.cycle_task(-1),
            ViewPicker => self.popup = Some(Popup::scope(self)),
            ViewPin => match self.selected_project_name() {
                Some(p) => {
                    let mut on = false;
                    self.update_projects(|v| on = v.toggle_pin(&p));
                    let what = if on { "pinned" } else { "unpinned" };
                    self.set_status(format!("{what} {p}"), false);
                }
                None => self.set_status("no project on this row".into(), true),
            },
            ViewProjectUp | ViewProjectDown => match self.selected_project_name() {
                Some(p) => {
                    let names: Vec<String> =
                        self.cfg.projects.iter().map(|p| p.name.clone()).collect();
                    let d = if matches!(a, ViewProjectUp) { -1 } else { 1 };
                    self.update_projects(|v| v.shift(&names, &p, d));
                }
                None => self.set_status("no project on this row".into(), true),
            },
            ViewReset => {
                self.update_prefs(|p| *p = Default::default());
                self.set_status("view reset".into(), false);
            }
            Primary => self.primary().await?,
            Open | AgentOpenPlan | ReviewOpen | WorktreeOpenReview => {
                let url = if matches!(a, ReviewOpen | WorktreeOpenReview) {
                    self.selected_review_url()
                } else {
                    self.selected_url()
                };
                match url {
                    Some(u) if u.starts_with("remote:") => self.open_remote_plan(&u, false),
                    Some(u) => {
                        util::open_url(&u)?;
                        self.set_status(format!("opened {u}"), false)
                    }
                    None => match tabs::selected(self).and_then(|n| n.stopped_plan_address()) {
                        Some(addr) if !matches!(a, ReviewOpen | WorktreeOpenReview) => {
                            self.revive_plan(addr)
                        }
                        _ => self.set_status("nothing to open".into(), true),
                    },
                }
            }
            Yank | AgentCopyPlan | ReviewCopy => {
                let url = if matches!(a, ReviewCopy) {
                    self.selected_review_url()
                } else {
                    self.selected_url()
                };
                match url {
                    Some(u) if u.starts_with("remote:") => self.open_remote_plan(&u, true),
                    Some(u) => {
                        util::copy_to_clipboard(&u)?;
                        self.set_status(format!("copied {u}"), false)
                    }
                    None => self.set_status("nothing to copy".into(), true),
                }
            }
            GotoAgents | ReviewGotoAgents => self.goto(Tab::Agents),
            GotoMachines => self.goto(Tab::Machines),
            GotoWorktree | ReviewGotoWorktrees => self.goto(Tab::Tasks),
            GotoReview => self.goto(Tab::Reviews),
            AgentAttach => self.attach_selected().await?,
            AgentDiff => self.diff_selected(),
            MachineNext => self.cycle_machine(1),
            MachinePrev => self.cycle_machine(-1),
            FilterMachine => match tabs::selected(self) {
                Some(n) => {
                    let name = match &n.data {
                        tabs::NodeData::Machine(m) => m.row.name.clone(),
                        _ => tabs::machine_of(self, n.machine().as_deref()).1,
                    };
                    self.set_machine_scope(tabs::MachineScope::Machine(name))
                }
                None => self.set_status("no machine on this row".into(), true),
            },
            MachineShell | MachinePause | MachineResume | MachineKeep | MachineIdle
            | MachineStopStart | MachineDelete | MachineCreds => self.machine_action(a),
            Task(name) => self.run_task(&name).await?,
            // Only the label of the view submenu in the leader menu.
            ViewMenu => {}
            // Handled by `act_on_address` (a task row), else refused above.
            TaskAddAgent | TaskRestart | TaskModel | TaskEdit => {}
            FindNext => self.find(1),
            FindPrev => self.find(-1),
            FilterProject => match self.selected_project_name() {
                Some(p) => self.set_project(Some(p)),
                None => self.set_status("no project on this row".into(), true),
            },
            AgentSend => {
                if let Some(row) = self.selected_send_target() {
                    self.want_choices(&row.adapter, row.cwd.clone());
                    self.popup = Some(Popup::message(self.selected_name(), row));
                } else {
                    self.set_status("no running agent on this row".into(), true);
                }
            }
            AgentRename => {
                let name = self.selected_name();
                self.popup = Some(Popup::rename(name));
            }
            AgentStop => {
                let name = self.selected_name();
                self.popup = Some(Popup::confirm(
                    format!("Stop the agent in `{name}`? (worktree is kept)"),
                    popups::PopupCmd::Stop(name),
                ));
            }
            WorktreeShell => {
                if let Some(w) = self.selected_worktree() {
                    let path = w.path.clone();
                    // The snapshot may not have seen the agent yet: the registry knows the
                    // workspace's host session (`<task>+<agent>`), not just the folder name.
                    let here: Vec<String> = self
                        .cfg
                        .machines
                        .iter()
                        .filter(|(_, m)| m.provider.as_deref() == Some("local"))
                        .map(|(n, _)| n.clone())
                        .collect();
                    let session = self
                        .selected_session()
                        .or_else(|| {
                            fleet_core::registry::Registry::open()
                                .ok()?
                                .host_for_path(&w.path, &here)
                                .ok()?
                        })
                        .unwrap_or_else(|| w.name.clone());
                    let has = tmux::has_session(&session).await;
                    let sess = session.clone();
                    self.spawn("shell", async move {
                        if has {
                            tmux::new_window(&sess, &path).await?;
                        } else {
                            tmux::new_session(&sess, &path).await?;
                        }
                        tmux::attach(&sess).await?;
                        Ok(format!("shell in {sess}"))
                    });
                }
            }
            WorktreePush => {
                if let Some(w) = self.selected_worktree() {
                    let (path, branch) = (w.path.clone(), w.branch.clone());
                    match branch {
                        Some(b) => self.spawn("push", async move {
                            fleet_core::worktrees::git::push_set_upstream(&path, &b).await?;
                            Ok(format!("pushed {b}"))
                        }),
                        None => self.set_status("detached worktree: nothing to push".into(), true),
                    }
                }
            }
            WorktreePull => {
                if let Some(w) = self.selected_worktree() {
                    let path = w.path.clone();
                    self.spawn("pull", async move {
                        fleet_core::worktrees::git::pull_ff(&path).await?;
                        Ok("pulled".into())
                    });
                }
            }
            WorktreeClose => self.plan_close(),
            WorktreeGc => {
                let (f, cfg, tx) = (self.fleet.clone(), self.cfg.clone(), self.tx.clone());
                self.set_status("gc: planning…".into(), false);
                tokio::spawn(async move {
                    let _ = tx.send(Msg::GcPlan(cmd::gc::plan(&f, &cfg).await));
                });
            }
            WorktreeColumns => {
                self.tabs.show_paths = !self.tabs.show_paths;
            }
            ReviewStart => {
                if let Some(r) = self.selected_review() {
                    self.ask_review_machine(r.display_id.clone(), None);
                }
            }
            ReviewFilter => {
                let s = self.tabs.state_mut(Tab::Reviews);
                s.preset = (s.preset + 1) % tabs::reviews::PRESETS.len();
                let name = tabs::reviews::PRESETS[s.preset];
                self.set_status(format!("filter: {name}"), false);
            }
            TmuxKill => {
                if let Some(s) = self.selected_session() {
                    self.popup = Some(Popup::confirm(
                        format!("Kill tmux session `{s}`?"),
                        popups::PopupCmd::KillTmux(s),
                    ));
                }
            }
            TmuxRename => {
                if let Some(s) = self.selected_session() {
                    self.popup = Some(Popup::tmux_rename(s));
                }
            }
        }
        Ok(())
    }

    async fn run_popup_cmd(&mut self, c: popups::PopupCmd) -> Result<()> {
        use popups::PopupCmd::*;
        match c {
            StopAddr(addr) => {
                let engine = self.engine.clone();
                self.spawn("stop", async move {
                    cmd::task::stop(&engine, &Address::parse(&addr)?, &cmd::quiet()).await?;
                    Ok(format!("stopped {addr}"))
                });
            }
            RestartAddr(addr) => {
                let engine = self.engine.clone();
                self.spawn("restart", async move {
                    cmd::task::restart(
                        &engine,
                        &Address::parse(&addr)?,
                        None,
                        None,
                        true,
                        &cmd::quiet(),
                    )
                    .await?;
                    Ok(format!("restarted {addr}"))
                });
            }
            AddAgent(task) => {
                let engine = self.engine.clone();
                self.spawn("agent", async move {
                    let c = cmd::task::add_agent(
                        &engine,
                        cmd::task::AddAgentOpts {
                            task,
                            ..Default::default()
                        },
                        &cmd::quiet(),
                    )
                    .await?;
                    Ok(format!("added {}", c.address))
                });
            }
            SetModel { address, model } => {
                let engine = self.engine.clone();
                self.spawn("model", async move {
                    cmd::task::set_model(
                        &engine,
                        &Address::parse(&address)?,
                        &model,
                        true,
                        &cmd::quiet(),
                    )
                    .await?;
                    Ok(format!("{address} now on {model}"))
                });
            }
            SetContext { task, context } => {
                self.spawn("edit", async move {
                    cmd::task::edit(&task, None, Some(&context))?;
                    Ok(format!("{task}: context saved"))
                });
            }
            CloseAddr(plan) => {
                let engine = self.engine.clone();
                self.spawn("close", async move {
                    cmd::close_addr::apply(&engine, &plan, &cmd::quiet()).await?;
                    Ok(if plan.parks {
                        format!("closed {} ({} is parked)", plan.address, plan.task.name)
                    } else {
                        format!("closed {}", plan.address)
                    })
                });
            }
            CloseAddrForce(addr) => {
                let engine = self.engine.clone();
                self.spawn("close", async move {
                    let plan =
                        cmd::close_addr::plan(&engine, &Address::parse(&addr)?, true).await?;
                    cmd::close_addr::apply(&engine, &plan, &cmd::quiet()).await?;
                    Ok(format!("closed {addr} (forced)"))
                });
            }
            SetFilter(s) => self.tabs.state_mut(self.tab).filter = s,
            SetProject(p) => self.set_project(p),
            StartReview { id, task, machine } => self.start_review_task(id, task, machine),
            SetScope(kind, v) => self.set_scope(kind, v),
            RunCommand(line) => {
                // `:project [name]` is handled in-process (it is TUI state, not a subcommand).
                let words = shell_words::split(&line)?;
                if words.first().map(String::as_str) == Some("project") {
                    match words.get(1) {
                        Some(n) if n == "all" => self.set_project(None),
                        Some(n) => self.set_project(Some(n.clone())),
                        None => {
                            self.popup = Some(Popup::project(&self.cfg, self.tabs.project.clone()))
                        }
                    }
                    return Ok(());
                }
                // `:agent send lev8 hi` -> run `fleet agent send lev8 hi` as a child process,
                // suspended so interactive commands (attach, $EDITOR) work.
                let exe = std::env::current_exe()?;
                let args = words;
                let _ = self.tx.send(Msg::Suspend(Box::new(move || {
                    let st = std::process::Command::new(exe).args(&args).status()?;
                    if !st.success() {
                        anyhow::bail!("`fleet {line}` exited with {st}");
                    }
                    Ok(())
                })));
            }
            Start {
                task,
                name,
                prompt,
                repo,
                agent,
                mode,
                model,
                machine,
            } => {
                let engine = self.engine.clone();
                self.spawn("start", async move {
                    let out = cmd::start::start(
                        &engine,
                        cmd::start::StartOpts {
                            task: Some(task),
                            name,
                            prompt,
                            repo,
                            agent,
                            mode,
                            model,
                            skills: None,
                            base: None,
                            left_pane: None,
                            machine,
                            attach: false,
                        },
                        &cmd::quiet(),
                    )
                    .await?;
                    Ok(format!(
                        "started {} on {} (tmux {}, machine {})",
                        out.slug, out.branch, out.tmux_session, out.machine
                    ))
                });
            }
            Message {
                name,
                text,
                mode,
                model,
            } => {
                let target = self.selected_send_target();
                let engine = self.engine.clone();
                let cfg = self.cfg.clone();
                if let Some(addr) = tabs::selected(self).and_then(|n| n.address()) {
                    self.spawn("send", async move {
                        let msg = SendMsg { text, model, mode };
                        cmd::task::send(&engine, &Address::parse(&addr)?, &msg, &cmd::quiet())
                            .await?;
                        Ok(format!("sent to {addr}"))
                    });
                    return Ok(());
                }
                match target {
                    Some(row) if row.machine.is_some() => self.spawn("send", async move {
                        let t = cmd::remote_task::find_by_pane(
                            row.pane_target.as_deref().unwrap_or(""),
                        )?
                        .ok_or_else(|| anyhow::anyhow!("no fleet task for this remote agent"))?;
                        let r = cmd::remote_task::reach(&cfg, t)?;
                        cmd::remote_task::send(&r, &text, mode.as_deref(), model.as_deref())
                            .await?;
                        Ok(format!("sent to {name}"))
                    }),
                    Some(row) => self.spawn("send", async move {
                        let a = engine.agent_adapter(&row.adapter).ok_or_else(|| {
                            anyhow::anyhow!("agent `{}` is not enabled", row.adapter)
                        })?;
                        let what = [mode.as_deref(), model.as_deref()]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let msg = SendMsg { text, model, mode };
                        cmd::send::check_override(a, &row.cwd, &msg, &cmd::quiet()).await?;
                        a.send(&row, &msg).await?;
                        Ok(if what.is_empty() {
                            format!("sent to {name}")
                        } else {
                            format!("sent to {name} ({what})")
                        })
                    }),
                    None => self.set_status("no running agent".into(), true),
                }
            }
            Rename { old, new } => {
                let cfg = self.cfg.clone();
                self.spawn("rename", async move {
                    let r = cmd::rename::rename(&cfg, &old, &new, &cmd::quiet()).await?;
                    Ok(format!("renamed to {}", r.slug))
                });
            }
            Stop(name) => {
                let f = self.fleet.clone();
                let cfg = self.cfg.clone();
                self.spawn("stop", async move {
                    cmd::send::stop(&cfg, &f, &name).await?;
                    Ok(format!("stopped {name}"))
                });
            }
            CloseRemote(slug) => {
                let cfg = self.cfg.clone();
                // `spawn` refreshes the machine list afterwards.
                self.spawn("close", async move {
                    let t = cmd::remote_task::find(&slug)?
                        .ok_or_else(|| anyhow::anyhow!("{slug} is not an open remote task"))?;
                    let r = cmd::remote_task::reach(&cfg, t)?;
                    cmd::remote_task::close(&r, false, &cmd::quiet()).await?;
                    Ok(format!("closed {slug}"))
                });
            }
            DeleteMachine(name) => {
                let cfg = self.cfg.clone();
                self.spawn("delete", async move {
                    let (_, ad, r) = cmd::machine::find(&cfg, &name).await?;
                    ad.destroy(&r.id).await?;
                    if let Ok(reg) = fleet_core::registry::Registry::open() {
                        for t in reg.open_tasks().unwrap_or_default() {
                            if t.machine_id == r.id {
                                reg.close(&t.workspace_id).ok();
                            }
                        }
                    }
                    Ok(format!("deleted {name}"))
                });
            }
            KillTmux(s) => self.spawn("kill", async move {
                tmux::kill_session(&s).await?;
                Ok(format!("killed {s}"))
            }),
            TmuxRename { old, new } => self.spawn("rename", async move {
                tmux::rename_session(&old, &new).await?;
                Ok(format!("renamed {old} -> {new}"))
            }),
            Close(plan) => {
                let engine = self.engine.clone();
                self.spawn("close", async move {
                    // A write: re-plan on an in-process snapshot that waited for the forge,
                    // not on whatever this Engine has cached (cold while a server feeds us).
                    let fresh = engine.snapshot(true).await;
                    let opts = cmd::close::CloseOpts { force: plan.force };
                    let rep = cmd::close::apply_real(&plan, &fresh, &opts, &cmd::quiet()).await?;
                    if !rep.ok() {
                        anyhow::bail!("{}", rep.failure_lines().join(" · "));
                    }
                    Ok(format!("closed {}", plan.target.name))
                });
            }
            ApplyGc(plan) => {
                let (engine, cfg) = (self.engine.clone(), self.cfg.clone());
                self.spawn("gc", async move {
                    // Wait for reviews and merged lookups: without them every merged verdict
                    // reads as "in use" and each item is skipped as changed since the dry run.
                    let fresh = engine.snapshot(true).await;
                    let res = cmd::gc::apply(&plan, &fresh, &cfg, &cmd::quiet()).await;
                    let failed: Vec<_> = res.iter().filter(|r| !r.ok()).collect();
                    if !failed.is_empty() {
                        anyhow::bail!(
                            "{} of {} not done (each rolled back or skipped): {}",
                            failed.len(),
                            res.len(),
                            failed
                                .iter()
                                .flat_map(|r| r.failure_lines().into_iter().take(1))
                                .collect::<Vec<_>>()
                                .join(" · ")
                        );
                    }
                    Ok(format!("gc: {} items applied", res.len()))
                });
            }
        }
        Ok(())
    }

    /// `w x`: close the task of the selected row (worktree, agent, session or pane). The plan
    /// needs git reads, so it is built in the background and opens the popup when ready.
    fn plan_close(&mut self) {
        let Some(n) = tabs::selected(self) else {
            return;
        };
        if let Some(t) = self.remote_task_of(&n) {
            self.popup = Some(Popup::confirm(
                format!(
                    "Close {} on its cloud machine? Refused if files are uncommitted or commits unpushed.",
                    t.slug
                ),
                popups::PopupCmd::CloseRemote(t.slug),
            ));
            return;
        }
        if let tabs::NodeData::Review(v) = &n.data {
            if v.worktrees.len() > 1 {
                self.set_status(
                    format!(
                        "{} has {} local worktrees: unfold it (l) and select one",
                        v.review.display_id,
                        v.worktrees.len()
                    ),
                    true,
                );
                return;
            }
        }
        // A worktree row (or anything on one); else a tmux session/pane whose folder is
        // gone: close resolves its leftovers (branch, session, registry task) by name.
        let target = match (n.worktree().cloned(), &n.data) {
            (Some(w), _) => Ok(w),
            (None, tabs::NodeData::Session { name, panes, .. })
                if panes.iter().any(|p| !p.pane.cwd.exists()) =>
            {
                Err(name.clone())
            }
            (None, tabs::NodeData::Pane(p)) if !p.pane.cwd.exists() => Err(p.pane.session.clone()),
            _ => {
                self.set_status("no worktree on this row: nothing to close".into(), true);
                return;
            }
        };
        let label = match &target {
            Ok(w) => w.name.clone(),
            Err(s) => s.clone(),
        };
        let (f, cfg, tx) = (self.fleet.clone(), self.cfg.clone(), self.tx.clone());
        self.set_status(format!("close {label}: planning…"), false);
        tokio::spawn(async move {
            let r = async {
                let resolved = match target {
                    Ok(w) => {
                        let project = cfg
                            .project(&w.repo)
                            .cloned()
                            .ok_or_else(|| anyhow::anyhow!("project {} not in config", w.repo))?;
                        cmd::close::Resolved::worktree(project, w.path.clone())
                    }
                    Err(session) => cmd::close::resolve(&f, &cfg, &session, None).await?,
                };
                let facts = cmd::close::gather(&resolved, &f).await?;
                cmd::close::plan(&facts, &cmd::close::CloseOpts::default())
            }
            .await;
            let _ = tx.send(match r {
                Ok(p) => Msg::ClosePlan(Box::new(p)),
                Err(e) => Msg::Status(format!("close: {e:#}"), true),
            });
        });
    }

    // ───── selection helpers (delegated to the tab modules) ─────

    pub fn row_count(&self) -> usize {
        tabs::row_count(self)
    }

    fn goto(&mut self, to: Tab) {
        let keys = tabs::selected_keys(self);
        self.tab = to;
        if !keys.is_empty() {
            tabs::select_by_keys(self, &keys);
        }
    }

    /// Start a review task on review `id`: with more than one machine profile, first ask
    /// which machine (the task's own preselected); else start at once.
    pub fn ask_review_machine(&mut self, id: String, task: Option<String>) {
        let options: Vec<String> = self
            .cfg
            .machine_profiles()
            .into_iter()
            .map(|m| m.name)
            .collect();
        if options.len() < 2 {
            return self.start_review_task(id, task, None);
        }
        let project = self
            .selected_project_name()
            .or_else(|| self.tabs.project.clone())
            .and_then(|p| self.cfg.project(&p).cloned());
        let own = self
            .cfg
            .task(task.as_deref().unwrap_or("review"), project.as_ref())
            .map(|t| t.machine.name)
            .unwrap_or_else(|_| self.cfg.defaults.machine.clone());
        let selected = options.iter().position(|m| *m == own).unwrap_or(0);
        self.popup = Some(Popup::ReviewMachine {
            id,
            task,
            options,
            selected,
        });
    }

    /// Start (or re-run) a review agent for a review id like `!514` / `#12`.
    pub fn start_review_task(&mut self, id: String, task: Option<String>, machine: Option<String>) {
        let num: String = id.trim_start_matches(['!', '#']).to_string();
        let source = self.selected_review().map(|r| r.source).or_else(|| {
            self.fleet
                .reviews
                .iter()
                .find(|r| r.review.display_id == id)
                .map(|r| r.review.source.clone())
        });
        let repo = source.and_then(|s| {
            self.cfg
                .projects
                .iter()
                .find(|x| x.reviews.as_deref() == Some(s.as_str()))
                .map(|x| x.name.clone())
        });
        let engine = self.engine.clone();
        let on = machine.clone();
        self.spawn("review", async move {
            let out = cmd::review::start(
                &engine,
                cmd::review::ReviewOpts {
                    id_or_url: num,
                    task,
                    repo,
                    agent: None,
                    skills: None,
                    machine,
                    attach: false,
                },
                &cmd::quiet(),
            )
            .await?;
            Ok(match out {
                cmd::review::ReviewOutcome::Started { slug, .. } => match on {
                    Some(m) => format!("started {slug} on {m}"),
                    None => format!("started {slug}"),
                },
                cmd::review::ReviewOutcome::ReReviewed { slug, .. } => {
                    format!("re-review sent to {slug}")
                }
            })
        });
    }

    /// The open remote task behind a row (an agent, worktree or session on a cloud machine).
    fn remote_task_of(&self, n: &tabs::Node) -> Option<fleet_core::registry::Task> {
        n.machine()?;
        let session = match &n.data {
            tabs::NodeData::Session { name, .. } => Some(name.clone()),
            _ => n
                .pane_target()
                .map(|t| t.split(':').next().unwrap_or(&t).to_string())
                .or_else(|| n.worktree().map(|w| w.name.clone())),
        }?;
        cmd::remote_task::find_by_pane(&session).ok().flatten()
    }

    /// Compute a terminal command in the background, then run it: in a new tmux window when
    /// fleet runs inside tmux (the TUI stays), else with the TUI suspended.
    fn run_tty<F>(&self, label: &'static str, fut: F)
    where
        F: std::future::Future<Output = Result<Vec<String>>> + Send + 'static,
    {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(Msg::Status(format!("{label}…"), false));
            let cmd = match fut.await {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Msg::Status(format!("{label}: {e:#}"), true));
                    return;
                }
            };
            if tmux::inside_tmux() {
                match fleet_core::machines::remote::open_tty(&cmd, label).await {
                    Ok(()) => {
                        let _ =
                            tx.send(Msg::Status(format!("{label}: opened a tmux window"), false));
                    }
                    Err(e) => {
                        let _ = tx.send(Msg::Status(format!("{label}: {e:#}"), true));
                    }
                }
            } else {
                let _ = tx.send(Msg::Suspend(Box::new(move || {
                    let st = std::process::Command::new(&cmd[0])
                        .args(&cmd[1..])
                        .status()?;
                    if !st.success() {
                        anyhow::bail!("{} exited with {st}", cmd[0]);
                    }
                    Ok(())
                })));
            }
        });
    }

    /// Open the plan of an agent fleet stopped while its plan waited (`stopped · plan`): its
    /// review page died with the process, so restart it (it is told to submit the plan
    /// again), wait for the new page, open it.
    fn revive_plan(&mut self, addr: String) {
        self.set_status(
            format!("reviving {addr}, the plan opens when it is ready"),
            false,
        );
        let (engine, tx) = (self.engine.clone(), self.tx.clone());
        tokio::spawn(async move {
            let r: Result<String> = async {
                let address = Address::parse(&addr)?;
                let running = |f: &fleet_core::model::Fleet| {
                    f.task_views
                        .iter()
                        .flat_map(|t| t.agents())
                        .find(|a| a.address == addr)
                        .and_then(|a| a.run.clone())
                };
                // Pressed twice: the first press already started it; only wait.
                if running(&engine.snapshot(false).await).is_none() {
                    cmd::task::restart(&engine, &address, None, None, true, &cmd::quiet()).await?;
                }
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
                while std::time::Instant::now() < deadline {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    if let Some(u) = running(&engine.snapshot(false).await).and_then(|r| r.plan_url)
                    {
                        util::open_url(&u)?;
                        return Ok(format!("opened the plan of {addr}"));
                    }
                }
                Ok(format!(
                    "{addr} is running but has not resubmitted its plan"
                ))
            }
            .await;
            let _ = tx.send(match r {
                Ok(s) => Msg::Status(s, false),
                Err(e) => Msg::Status(format!("revive {addr}: {e:#}"), true),
            });
        });
    }

    /// `remote:PORT` (a plan on a cloud machine) -> a private link, opened or copied.
    fn open_remote_plan(&mut self, url: &str, copy: bool) {
        let Some(port) = url
            .strip_prefix("remote:")
            .and_then(|p| p.parse::<u16>().ok())
        else {
            return;
        };
        let Some(t) = tabs::selected(self).and_then(|n| self.remote_task_of(&n)) else {
            self.set_status("no fleet task for this remote plan".into(), true);
            return;
        };
        let cfg = self.cfg.clone();
        self.spawn("plan", async move {
            let r = cmd::remote_task::reach(&cfg, t)?;
            let u = cmd::remote_task::plan_url(&r, port).await?;
            if copy {
                util::copy_to_clipboard(&u)?;
                Ok("copied the plan link".into())
            } else {
                util::open_url(&u)?;
                Ok("opened the plan".into())
            }
        });
    }

    /// `Space d`: nvim diff against the base, in the task's tmux session on its machine.
    fn diff_selected(&mut self) {
        let Some(n) = tabs::selected(self) else {
            return;
        };
        let name = n.name();
        let cfg = self.cfg.clone();
        if let Some(t) = self.remote_task_of(&n) {
            let base = cfg
                .project(&t.repo)
                .map(|p| p.base.clone())
                .unwrap_or_else(|| "main".into());
            // Through the machine's process host (a `diff` window), then attached.
            self.spawn("diff", async move {
                let r = cmd::remote_task::reach(&cfg, t)?;
                cmd::remote_task::diff(&r, &base).await?;
                Ok("diff opened".into())
            });
            return;
        }
        let _ = self.tx.send(Msg::Suspend(Box::new(move || {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(cmd::send::diff(&cfg, &name))
        })));
    }

    /// Machine-row actions (`Space` on a Machines row).
    fn machine_action(&mut self, a: Action) {
        let Some(m) = tabs::selected(self).and_then(|n| match n.data {
            tabs::NodeData::Machine(m) => Some(m),
            _ => None,
        }) else {
            self.set_status("select a machine row (Machines tab)".into(), true);
            return;
        };
        let name = m.row.name.clone();
        let cfg = self.cfg.clone();
        match a {
            Action::MachineShell => {
                let local = m.row.provider == "local";
                self.run_tty("shell", async move {
                    let (_, ad, r) = cmd::machine::find(&cfg, &name).await?;
                    let sh = if local {
                        vec![std::env::var("SHELL").unwrap_or_else(|_| "sh".into())]
                    } else {
                        vec![]
                    };
                    ad.tty_command(&r.id, &sh).await
                });
            }
            Action::MachineCreds => {
                if m.row.provider == "local" {
                    self.set_status(
                        format!("{name} is this computer; it already has its credentials"),
                        true,
                    );
                    return;
                }
                self.spawn("credentials", async move {
                    let r = cmd::creds::push(&cfg, Some(&name)).await?;
                    let p = r
                        .into_iter()
                        .next()
                        .ok_or_else(|| anyhow::anyhow!("no machine {name}"))?;
                    match p.result {
                        Ok(r) => Ok(format!("credentials on {}: {}", p.machine, r.label())),
                        Err(e) => anyhow::bail!("credentials on {}: {e}", p.machine),
                    }
                });
            }
            Action::MachineDelete => {
                self.popup = Some(Popup::confirm(
                    format!(
                        "Delete machine {name} and everything on it? Tasks on it: {}",
                        if m.tasks.is_empty() {
                            "none".to_string()
                        } else {
                            m.tasks.join(", ")
                        }
                    ),
                    popups::PopupCmd::DeleteMachine(name),
                ));
            }
            _ => {
                let idle_next = match m.row.idle_after.map(|d| d.as_secs() / 60) {
                    Some(10) => Some(std::time::Duration::from_secs(1800)),
                    Some(30) => None,
                    _ => Some(std::time::Duration::from_secs(600)),
                };
                let running = m.row.state.is_running();
                self.spawn("machine", async move {
                    let (_, ad, r) = cmd::machine::find(&cfg, &name).await?;
                    let msg = match a {
                        Action::MachinePause => {
                            ad.pause(&r.id).await?;
                            format!("paused {name}")
                        }
                        Action::MachineResume => {
                            ad.resume(&r.id).await?;
                            format!("resumed {name}")
                        }
                        Action::MachineKeep => {
                            ad.keepalive(&r.id, "fleet-keep", std::time::Duration::from_secs(3600))
                                .await?;
                            format!("keeping {name} awake for 1h")
                        }
                        Action::MachineIdle => {
                            ad.set_idle(&r.id, idle_next).await?;
                            format!(
                                "{name}: idle pause {}",
                                idle_next
                                    .map(|d| format!("{}m", d.as_secs() / 60))
                                    .unwrap_or_else(|| "off".into())
                            )
                        }
                        Action::MachineStopStart if running => {
                            ad.stop(&r.id).await?;
                            format!("stopped {name}")
                        }
                        Action::MachineStopStart => {
                            ad.start(&r.id).await?;
                            format!("started {name}")
                        }
                        _ => String::new(),
                    };
                    Ok(msg)
                });
            }
        }
    }

    /// Machines start unfolded (their sessions show) the first time they appear.
    fn unfold_new_machines(&mut self, f: &Fleet) {
        for m in &f.machines {
            if self.seen_machines.insert(m.row.name.clone()) {
                self.tabs
                    .machines
                    .unfolded
                    .insert(tabs::RowKey::Machine(m.row.name.clone()));
            }
        }
    }

    /// `] m` / `[ m`: all → each provider in use → all.
    fn cycle_machine(&mut self, dir: i32) {
        let mut scopes = vec![tabs::MachineScope::All];
        for m in &self.fleet.machines {
            let p = tabs::MachineScope::Provider(m.row.provider.clone());
            if !scopes.contains(&p) {
                scopes.push(p);
            }
        }
        let cur = scopes
            .iter()
            .position(|s| *s == self.tabs.machine)
            .unwrap_or(0) as i32;
        let next = (cur + dir).rem_euclid(scopes.len() as i32) as usize;
        self.set_machine_scope(scopes[next].clone());
    }

    pub fn set_machine_scope(&mut self, s: tabs::MachineScope) {
        self.tabs.machine = s;
        if let Some(t) = &self.tabs.task {
            if !self.scopable_tasks().contains(t) {
                self.tabs.task = None;
            }
        }
        for t in Tab::ALL {
            self.tabs.state_mut(t).selected = 0;
        }
        self.set_status(format!("machine: {}", self.tabs.machine.label()), false);
    }

    /// `] s` / `[ s`: all → needs you → … → merged → all, on this tab.
    fn cycle_status(&mut self, dir: i32) {
        let mut all: Vec<Option<StatusFilter>> = vec![None];
        all.extend(StatusFilter::ALL.iter().copied().map(Some));
        let cur = all
            .iter()
            .position(|s| *s == self.prefs(self.tab).status)
            .unwrap_or(0) as i32;
        let next = all[(cur + dir).rem_euclid(all.len() as i32) as usize];
        self.set_status_filter(next);
    }

    pub fn set_status_filter(&mut self, s: Option<StatusFilter>) {
        self.update_prefs(|p| p.status = s);
        let s = s.map(|s| s.label()).unwrap_or("all");
        self.set_status(format!("status: {s}"), false);
    }

    /// The open fleet tasks the task scope cycles through: those in the project and machine
    /// scopes, by name.
    pub fn scopable_tasks(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .fleet
            .task_views
            .iter()
            .filter(|t| !t.untracked)
            .filter(|t| {
                self.tabs
                    .project
                    .as_deref()
                    .is_none_or(|p| t.project.as_deref() == Some(p))
            })
            .filter(|t| {
                t.workspaces.is_empty()
                    || t.workspaces.iter().any(|w| {
                        tabs::in_machine_scope(self, w.remote.then_some(w.machine_name.as_str()))
                    })
            })
            .map(|t| t.name.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Apply a filter-picker choice.
    pub fn set_scope(&mut self, kind: crate::tui::popups::ScopeKind, v: Option<String>) {
        use crate::tui::popups::ScopeKind;
        match kind {
            ScopeKind::Project => self.set_project(v),
            ScopeKind::Task => self.set_task_scope(v),
            ScopeKind::Machine => self.set_machine_scope(match v {
                None => tabs::MachineScope::All,
                Some(p) => match p.strip_prefix("provider:") {
                    Some(p) => tabs::MachineScope::Provider(p.to_string()),
                    None => tabs::MachineScope::Machine(p),
                },
            }),
            ScopeKind::Status => self.set_status_filter(
                v.and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok()),
            ),
        }
    }

    /// `] t` / `[ t`: task1 → task2 → … → all.
    fn cycle_task(&mut self, dir: i32) {
        let mut all: Vec<Option<String>> = self.scopable_tasks().into_iter().map(Some).collect();
        if all.is_empty() {
            self.set_status("no open task in scope".into(), true);
            return;
        }
        all.push(None);
        let cur = all
            .iter()
            .position(|n| *n == self.tabs.task)
            .unwrap_or(all.len() - 1) as i32;
        let next = (cur + dir).rem_euclid(all.len() as i32) as usize;
        self.set_task_scope(all[next].clone());
    }

    pub fn set_task_scope(&mut self, t: Option<String>) {
        self.tabs.task = t;
        for t in Tab::ALL {
            self.tabs.state_mut(t).selected = 0;
        }
        self.set_status(
            format!("task: {}", self.tabs.task.as_deref().unwrap_or("all")),
            false,
        );
    }

    /// `p` / `P`: project1 → project2 → … → all.
    fn cycle_project(&mut self, dir: i32) {
        let names: Vec<Option<String>> = self
            .cfg
            .projects
            .iter()
            .map(|p| Some(p.name.clone()))
            .chain(std::iter::once(None))
            .collect();
        if names.len() <= 1 {
            return;
        }
        let cur = names
            .iter()
            .position(|n| *n == self.tabs.project)
            .unwrap_or(names.len() - 1) as i32;
        let next = (cur + dir).rem_euclid(names.len() as i32) as usize;
        self.set_project(names[next].clone());
    }

    pub fn set_project(&mut self, p: Option<String>) {
        if let Some(n) = &p {
            if self.cfg.project(n).is_none() {
                self.set_status(format!("unknown project `{n}`"), true);
                return;
            }
        }
        self.tabs.project = p;
        for t in Tab::ALL {
            self.tabs.state_mut(t).selected = 0;
        }
        // A task scope outside the new project would show nothing: drop it.
        if let Some(t) = &self.tabs.task {
            if !self.scopable_tasks().contains(t) {
                self.tabs.task = None;
            }
        }
        self.rebuild_keymap();
        self.save_client_state();
        self.set_status(
            format!("project: {}", self.tabs.project.as_deref().unwrap_or("all")),
            false,
        );
    }

    /// `Enter`, per node kind.
    fn primary(&mut self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + '_>> {
        Box::pin(async move {
            let Some(n) = tabs::selected(self) else {
                return Ok(());
            };
            match &n.data {
                tabs::NodeData::Machine(_) => self.act(Action::MachineShell).await,
                tabs::NodeData::Task(_) if n.has_children && !n.unfolded => {
                    tabs::expand(self);
                    Ok(())
                }
                tabs::NodeData::Task(_) | tabs::NodeData::Workspace { .. } => {
                    self.act(Action::AgentAttach).await
                }
                tabs::NodeData::Project { .. } | tabs::NodeData::Provider { .. } => {
                    if n.unfolded {
                        tabs::collapse(self)
                    } else {
                        tabs::expand(self)
                    }
                    Ok(())
                }
                tabs::NodeData::Agent { .. }
                | tabs::NodeData::Session { .. }
                | tabs::NodeData::Pane(_) => self.attach_selected().await,
                tabs::NodeData::Worktree(v) => {
                    if v.agents.is_empty() && n.pane_target().is_none() {
                        self.act(Action::WorktreeShell).await
                    } else {
                        self.attach_selected().await
                    }
                }
                tabs::NodeData::Review(v) => {
                    if n.has_children {
                        if !n.unfolded {
                            tabs::expand(self);
                        } else {
                            self.attach_selected().await?;
                        }
                        Ok(())
                    } else {
                        let id = v.review.display_id.clone();
                        if self.cfg.machine_profiles().len() > 1 {
                            // The machine picker is the confirmation.
                            self.ask_review_machine(id, None);
                        } else {
                            self.popup = Some(Popup::confirm(
                                format!(
                                    "Start a review agent for {id}? (detached worktree + tmux session)"
                                ),
                                popups::PopupCmd::StartReview {
                                    id,
                                    task: None,
                                    machine: None,
                                },
                            ));
                        }
                        Ok(())
                    }
                }
            }
        })
    }

    async fn attach_selected(&mut self) -> Result<()> {
        if let Some(n) = tabs::selected(self) {
            if let Some(t) = self.remote_task_of(&n) {
                let cfg = self.cfg.clone();
                let at = fleet_core::hosts::HostRef::new(&t.tmux_session, t.layout);
                let name = if t.agent_id.is_some() {
                    fleet_core::hosts::AGENT
                } else {
                    "term-1"
                };
                let tx = self.tx.clone();
                self.run_tty("attach", async move {
                    let r = cmd::remote_task::reach(&cfg, t)?;
                    if let Some(w) = cmd::remote_task::refresh_credentials(&r).await {
                        let _ = tx.send(Msg::Status(w, true));
                    }
                    let argv = fleet_core::hosts::attach_argv(&at, name, None);
                    r.adapter.tty_command(&r.task.machine_id, &argv).await
                });
                return Ok(());
            }
        }
        let Some(target) = tabs::selected_pane_target(self) else {
            self.set_status("no tmux pane on this row".into(), true);
            return Ok(());
        };
        let session = target.split(':').next().unwrap_or(&target).to_string();
        if !tmux::has_session(&session).await {
            let n = tabs::selected(self);
            let machine = n.as_ref().and_then(|n| n.machine());
            let addr = n.and_then(|n| n.address());
            self.set_status(no_session(&session, machine, addr), true);
            return Ok(());
        }
        if tmux::inside_tmux() {
            tmux::attach(&target).await?;
            self.set_status(format!("switched to {target}"), false);
        } else {
            let _ = self.tx.send(Msg::Suspend(Box::new(move || {
                let rt = tokio::runtime::Handle::try_current();
                match rt {
                    Ok(h) => h.block_on(tmux::attach(&target)),
                    Err(_) => tokio::runtime::Runtime::new()?.block_on(tmux::attach(&target)),
                }
            })));
        }
        Ok(())
    }

    pub fn selected_url(&self) -> Option<String> {
        tabs::selected_plan_url(self).or_else(|| self.selected_review_url())
    }

    pub fn selected_review_url(&self) -> Option<String> {
        self.selected_review().map(|r| r.url.clone())
    }

    /// A task verb on a task, workspace or tracked agent row. `Ok(false)` = not a task verb:
    /// the row's other meaning applies.
    async fn act_on_address(&mut self, a: &Action, addr: String) -> Result<bool> {
        use Action::*;
        let n = tabs::selected(self);
        let task = addr.split('/').next().unwrap_or(&addr).to_string();
        match a {
            AgentAttach => self.attach_address(addr),
            AgentStop => {
                self.popup = Some(Popup::confirm(
                    format!(
                        "Stop {addr}? Its records, checkout and conversation stay; fleet restart {addr} brings it back."
                    ),
                    popups::PopupCmd::StopAddr(addr),
                ))
            }
            TaskRestart => {
                self.popup = Some(Popup::confirm(
                    format!("Restart {addr}? Agents continue their conversations."),
                    popups::PopupCmd::RestartAddr(addr),
                ))
            }
            TaskAddAgent => {
                self.popup = Some(Popup::confirm(
                    format!(
                        "Add an agent ({}) to {task}, in its own workspace?",
                        self.cfg.defaults.agent
                    ),
                    popups::PopupCmd::AddAgent(task),
                ))
            }
            TaskModel => {
                let current = n
                    .as_ref()
                    .and_then(|n| n.agents().first().and_then(|r| r.model.clone()))
                    .unwrap_or_default();
                self.popup = Some(Popup::Input {
                    title: format!("model for {addr} (it resumes its conversation)"),
                    value: current,
                    kind: popups::InputKind::Model(addr),
                });
            }
            TaskEdit => {
                let current = self
                    .fleet
                    .task_views
                    .iter()
                    .find(|t| t.name == task)
                    .and_then(|t| t.context.clone())
                    .unwrap_or_default();
                self.popup = Some(Popup::Input {
                    title: format!("context of {task} (every agent's brief)"),
                    value: current,
                    kind: popups::InputKind::Context(task),
                });
            }
            AgentRename => self.popup = Some(Popup::rename(task)),
            WorktreeClose => self.plan_close_address(addr),
            WorktreeShell => {
                let engine = self.engine.clone();
                let (tx, a2) = (self.tx.clone(), addr.clone());
                tokio::spawn(async move {
                    let r = cmd::task::add_terminal(
                        &engine,
                        &Address::parse(&a2).unwrap_or_else(|_| Address::parse("x").unwrap()),
                        false,
                        None,
                        None,
                        None,
                        &cmd::quiet(),
                    )
                    .await;
                    let _ = tx.send(match r {
                        Ok(t) => Msg::Status(format!("opened {t}"), false),
                        Err(e) => Msg::Status(format!("new terminal: {e:#}"), true),
                    });
                });
            }
            WorktreePush => {
                let engine = self.engine.clone();
                self.spawn("push", async move {
                    cmd::task::push(&engine, &Address::parse(&addr)?, &cmd::quiet()).await
                });
            }
            WorktreePull => {
                let engine = self.engine.clone();
                self.spawn("pull", async move {
                    cmd::task::pull(&engine, &Address::parse(&addr)?, None, false, &cmd::quiet())
                        .await?;
                    Ok(format!("pulled into {addr}"))
                });
            }
            AgentDiff => self.diff_address(addr),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// View an address: inside tmux, switch this client to it; else suspend the TUI and
    /// attach (a sandbox workspace through its machine's terminal command).
    fn attach_address(&mut self, addr: String) {
        let engine = self.engine.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let plan = match Address::parse(&addr) {
                Ok(a) => cmd::task::attach_command(&engine, &a, None).await,
                Err(e) => Err(e),
            };
            let plan = match plan {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(Msg::Status(format!("attach: {e:#}"), true));
                    return;
                }
            };
            if tmux::inside_tmux() {
                let r = match &plan.local_target {
                    Some(t) => tmux::attach(t).await,
                    None => fleet_core::machines::remote::open_tty(&plan.argv, &plan.title).await,
                };
                let _ = tx.send(match r {
                    Ok(()) => Msg::Status(format!("attached {addr}"), false),
                    Err(e) => Msg::Status(format!("attach: {e:#}"), true),
                });
                return;
            }
            let argv = plan.argv;
            let _ = tx.send(Msg::Suspend(Box::new(move || {
                let st = std::process::Command::new(&argv[0])
                    .args(&argv[1..])
                    .status()?;
                if !st.success() {
                    anyhow::bail!("{} exited with {st}", argv[0]);
                }
                Ok(())
            })));
        });
    }

    /// `Space d` on a workspace: nvim's diff against the base, in its checkout.
    fn diff_address(&mut self, addr: String) {
        let ws = self
            .fleet
            .task_views
            .iter()
            .flat_map(|t| t.workspaces.iter().map(move |w| (t, w)))
            .find(|(t, w)| w.address == addr || (t.name == addr && t.workspaces.len() == 1));
        let Some((t, w)) = ws else {
            self.set_status(format!("{addr}: select one workspace to diff"), true);
            return;
        };
        let base = t.base.clone().unwrap_or_else(|| "main".into());
        if w.remote {
            let cfg = self.cfg.clone();
            let name = w.address.clone();
            self.spawn("diff", async move {
                let t = cmd::remote_task::find(&name)?
                    .ok_or_else(|| anyhow::anyhow!("{name} is not an open remote workspace"))?;
                let r = cmd::remote_task::reach(&cfg, t)?;
                cmd::remote_task::diff(&r, &base).await?;
                Ok(format!("diff of {name}"))
            });
            return;
        }
        let path = w.path.clone();
        let _ = self.tx.send(Msg::Suspend(Box::new(move || {
            let c =
                format!("nvim -c 'DiffviewOpen origin/{base}' || git diff origin/{base} | less -R");
            std::process::Command::new("sh")
                .arg("-c")
                .arg(c)
                .current_dir(&path)
                .status()?;
            Ok(())
        })));
    }

    /// `Space x` on a task row: plan `fleet close <address>` in the background, then show it.
    fn plan_close_address(&mut self, addr: String) {
        let (engine, tx) = (self.engine.clone(), self.tx.clone());
        self.set_status(format!("close {addr}: planning…"), false);
        tokio::spawn(async move {
            let r = match Address::parse(&addr) {
                Ok(a) => cmd::close_addr::plan(&engine, &a, false).await,
                Err(e) => Err(e),
            };
            let _ = tx.send(match r {
                Ok(p) => Msg::AddrClosePlan(Box::new(p)),
                Err(e) => Msg::Status(format!("close: {e:#}"), true),
            });
        });
    }

    /// What the leader menu is about: the selected row's kind.
    pub fn row_kind(&self) -> RowKind {
        match tabs::selected(self).map(|n| n.data) {
            Some(tabs::NodeData::Task(_)) | Some(tabs::NodeData::Workspace { .. }) => RowKind::Task,
            Some(tabs::NodeData::Agent { .. }) => RowKind::Agent,
            Some(tabs::NodeData::Worktree(_)) => RowKind::Worktree,
            Some(tabs::NodeData::Review(_)) => RowKind::Review,
            Some(tabs::NodeData::Session { .. }) | Some(tabs::NodeData::Pane(_)) => RowKind::Tmux,
            Some(tabs::NodeData::Machine(_)) => RowKind::Machine,
            _ => RowKind::Other,
        }
    }

    /// The project the selected row belongs to, if any.
    pub fn selected_project_name(&self) -> Option<String> {
        let n = tabs::selected(self)?;
        match &n.data {
            tabs::NodeData::Project { name, .. } => Some(name.clone()),
            tabs::NodeData::Agent { project, .. } => project.clone(),
            tabs::NodeData::Review(v) => self
                .cfg
                .projects
                .iter()
                .find(|p| p.reviews.as_deref() == Some(v.review.source.as_str()))
                .map(|p| p.name.clone()),
            _ => n.worktree().map(|w| w.repo.clone()),
        }
        .filter(|name| self.cfg.project(name).is_some())
    }

    /// The keymap depends on the project scope (per-project keys and tasks).
    fn rebuild_keymap(&mut self) {
        let project = self
            .tabs
            .project
            .as_deref()
            .and_then(|p| self.cfg.project(p));
        self.keymap = Keymap::from_config(&self.cfg, project);
        for e in &self.keymap.overrides_errors.clone() {
            self.set_status(e.clone(), true);
        }
    }

    /// `f` / `F`: the next / previous row that matches the filter text; with no filter, the
    /// next / previous row that needs you.
    fn find(&mut self, dir: i32) {
        let count = self.row_count();
        if count == 0 {
            return;
        }
        let st = self.tabs.state(self.tab);
        let filter = st.filter.to_lowercase();
        let start = st.selected;
        let matches = |i: usize| -> bool {
            let Some(n) = tabs::node_at(self, i) else {
                return false;
            };
            if filter.is_empty() {
                n.agents().iter().any(|a| a.activity.is_waiting())
            } else {
                n.name().to_lowercase().contains(&filter)
            }
        };
        for step in 1..=count {
            let i = (start as i64 + dir as i64 * step as i64).rem_euclid(count as i64) as usize;
            if matches(i) {
                self.tabs.state_mut(self.tab).selected = i;
                return;
            }
        }
        self.set_status(
            if filter.is_empty() {
                "no row needs you".into()
            } else {
                format!("no other row matches `{}`", st.filter)
            },
            false,
        );
    }

    /// Start a task from config on the selected row: `project` tasks open the start popup
    /// prefilled; `review` tasks start on the selected review.
    async fn run_task(&mut self, name: &str) -> Result<()> {
        let project = self
            .selected_project_name()
            .or_else(|| self.tabs.project.clone())
            .and_then(|p| self.cfg.project(&p).cloned());
        let task = match self.cfg.task(name, project.as_ref()) {
            Ok(t) => t,
            Err(e) => {
                self.set_status(format!("task {name}: {e:#}"), true);
                return Ok(());
            }
        };
        match task.on {
            fleet_core::config::On::Review => match self.selected_review() {
                Some(r) => self.ask_review_machine(r.display_id.clone(), Some(name.to_string())),
                None => self.set_status(
                    format!("task {name} runs on a review: select an MR/PR first"),
                    true,
                ),
            },
            fleet_core::config::On::Project => {
                let p = Popup::start_task(&self.cfg, project.as_ref(), &task);
                if let Popup::Start(f) = &p {
                    if let Some(dir) = f.repo_dir(&self.cfg) {
                        let agent = f.agent().to_string();
                        self.want_choices(&agent, dir);
                    }
                }
                self.popup = Some(p);
            }
        }
        Ok(())
    }

    pub fn selected_review(&self) -> Option<fleet_core::model::ReviewRow> {
        tabs::selected_review(self)
    }

    pub fn selected_worktree(&self) -> Option<fleet_core::model::WorktreeRow> {
        tabs::selected_worktree(self)
    }

    pub fn selected_session(&self) -> Option<String> {
        tabs::selected_pane_target(self).map(|t| t.split(':').next().unwrap_or(&t).to_string())
    }

    pub fn selected_name(&self) -> String {
        tabs::selected_name(self)
    }

    pub fn selected_send_target(&self) -> Option<fleet_core::model::AgentRow> {
        tabs::selected_send_target(self)
    }
}

/// Does a cached mode/model answer need loading (again)? Missing, failed, or older than
/// [`CHOICES_TTL`].
fn choices_stale(
    entry: Option<&(Instant, std::result::Result<Choices, String>)>,
    now: Instant,
) -> bool {
    match entry {
        None => true,
        Some((_, Err(_))) => true,
        Some((at, Ok(_))) => now.duration_since(*at) >= CHOICES_TTL,
    }
}

/// The status line when a row's tmux session is not on this computer's server. A row on
/// another machine (no fleet task here) keeps its session there: it is not gone, and a
/// restart from here would not help. Else the session is gone, and a fleet address names the
/// restart that brings it back.
fn no_session(session: &str, machine: Option<String>, addr: Option<String>) -> String {
    match (machine, addr) {
        (Some(m), _) => format!("tmux session {session} is on {m}, not on this computer"),
        (None, Some(a)) => {
            format!("tmux session {session} is gone; restart it with `fleet restart {a}`")
        }
        (None, None) => format!("tmux session {session} is gone"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_session_names_the_restart_only_on_this_computer() {
        assert_eq!(
            no_session("fix-a+opencode", None, Some("fix-a/opencode".into())),
            "tmux session fix-a+opencode is gone; restart it with `fleet restart fix-a/opencode`"
        );
        assert_eq!(no_session("x", None, None), "tmux session x is gone");
        let cloud = no_session("fix-b", Some("box-1".into()), Some("fix-b".into()));
        assert_eq!(
            cloud,
            "tmux session fix-b is on box-1, not on this computer"
        );
        assert!(!cloud.contains("restart"));
    }

    #[test]
    fn choices_reload_on_error_and_after_ttl() {
        let t0 = Instant::now();
        assert!(choices_stale(None, t0));
        assert!(choices_stale(Some(&(t0, Err("timed out".into()))), t0));
        let ok = (t0, Ok(Choices::default()));
        assert!(!choices_stale(Some(&ok), t0));
        assert!(choices_stale(Some(&ok), t0 + CHOICES_TTL));
    }
}
