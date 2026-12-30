//! The window: what it knows, what it is doing, and the frame around every page.

use crate::{
    control::{Follow, control},
    fade::{self, REST},
    input::{Input, Typed},
    map::{Lights, Map, Place, Rest, State},
    model::{Bundle, Fate, From, Model, Row, Wishes},
    parts::Click,
    progress::{Before, Looking},
    stats::Stats,
    theme::{self, Theme},
    work::{Job, News, Program, ask},
};
use bb_engine::{
    bb_store::{self, Asleep, Cleanup, Keep, Kept, Removal, Settings, Shade, Store, Table, Until, now},
    talk::{Line, Needs, Ticked},
};
use bb_rules::{Group, RuleSet};
use bb_scan::{Part, Report};
use gpui::{
    App, AppContext, ClickEvent, ClipboardItem, Context, Entity, FocusHandle, FontWeight, IntoElement, KeyBinding, Role, SharedString, Subscription, Task,
    Toggled, UniformListScrollHandle, Window, WindowAppearance, WindowControlArea, actions, canvas, div, point, prelude::*, px, size,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

actions!(byebytes, [NextStop, LastStop, Back, Find, GoTo, LookAgain, CloseWindow, Quit, Page1, Page2, Page3, Page4, Page5, Page6]);

/// A scan older than this is done again when the window opens.
const STALE: u64 = 10 * 60;
/// How often the window looks at a running job.
const BEAT: Duration = Duration::from_millis(33);
/// How long the bar at the top says what a scan came to.
const SAID: Duration = Duration::from_secs(6);
/// A difference this small between two scans is not worth a number.
const NOTHING_NEW: u64 = 50_000_000;

pub fn keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("tab", NextStop, None),
        KeyBinding::new("shift-tab", LastStop, None),
        KeyBinding::new("escape", Back, None),
        KeyBinding::new(main_key!("f"), Find, None),
        KeyBinding::new(main_key!("k"), GoTo, None),
        KeyBinding::new(main_key!("r"), LookAgain, None),
        KeyBinding::new(main_key!("w"), CloseWindow, None),
        KeyBinding::new(main_key!("q"), Quit, None),
        KeyBinding::new(main_key!("1"), Page1, None),
        KeyBinding::new(main_key!("2"), Page2, None),
        KeyBinding::new(main_key!("3"), Page3, None),
        KeyBinding::new(main_key!("4"), Page4, None),
        KeyBinding::new(main_key!("5"), Page5, None),
        KeyBinding::new(main_key!("6"), Page6, None),
    ]
}

/// Where everything is on this computer.
#[derive(Clone)]
pub struct Env {
    pub home: PathBuf,
    pub data: PathBuf,
    pub program: Program,
    pub rules: Arc<RuleSet>,
}

impl Env {
    pub fn here() -> Result<Self, String> {
        let home = std::env::home_dir().and_then(|h| bb_scan::real_path(&h)).ok_or("Your home folder could not be found.")?;
        let var = |name: &str| std::env::var(name).ok();
        // Tests set this, so they never touch a real history.
        let test = if cfg!(debug_assertions) { var("BYEBYTES_DATA").map(PathBuf::from) } else { None };
        Ok(Self {
            data: test.unwrap_or_else(|| bb_engine::data_folder(&home, &var)),
            program: Program { path: bb_platform::program("byebytes").map_err(|e| e.to_string())?, vars: vec![] },
            rules: Arc::new(RuleSet::built_in().map_err(|e| e.to_string())?),
            home,
        })
    }

    pub fn store(&self) -> Result<Store, String> {
        bb_platform::create_private(&self.data).map_err(|e| format!("{}: {e}", self.data.display()))?;
        Store::open(&self.file()).map_err(|e| e.to_string())
    }

    pub fn file(&self) -> PathBuf {
        self.data.join("history.db")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Clean,
    Keep,
    Worktrees,
    Stats,
    Schedule,
    Rules,
}

impl Page {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Clean, "Clean up"),
        (Self::Keep, "Keep"),
        (Self::Worktrees, "Worktrees"),
        (Self::Stats, "Stats"),
        (Self::Schedule, "Schedule"),
        (Self::Rules, "Rules"),
    ];

    /// How other programs ask for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Keep => "keep",
            Self::Worktrees => "worktrees",
            Self::Stats => "stats",
            Self::Schedule => "schedule",
            Self::Rules => "rules",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Done {
    pub removed: u64,
    pub held: u64,
    pub left: Vec<(PathBuf, String)>,
    /// What was free before it started.
    pub free_before: u64,
}

#[derive(Clone, Debug, Default)]
pub enum Phase {
    #[default]
    Ready,
    Cleaning(Done),
    Done(Done),
}

/// What the history file says about wishes and holds.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub settings: Settings,
    pub keeps: Vec<Kept>,
    pub held: Vec<Removal>,
    pub asleep: Vec<Asleep>,
    /// The scheduled cleanup that someone chose to skip.
    pub skipped: Option<u64>,
    pub last: Option<Cleanup>,
    /// Rules from an update that nobody has decided about.
    pub waiting: Vec<String>,
    /// A version that is newer than this one.
    pub newer: Option<bb_store::Version>,
}

impl Known {
    fn read(env: &Env) -> Result<Self, String> {
        let store = env.store()?;
        let text = |e: bb_store::Error| e.to_string();
        bb_engine::meet(&store, &env.rules).map_err(text)?;
        Ok(Self {
            settings: store.settings().map_err(text)?,
            keeps: store.keeps().map_err(text)?,
            held: store.in_state(bb_store::State::Held).map_err(text)?,
            asleep: store.asleep().map_err(text)?,
            skipped: store.mark("skip").map_err(text)?,
            last: store.cleanups_since(0).map_err(text)?.pop(),
            waiting: store.waiting().map_err(text)?,
            newer: store.newer_than(env!("CARGO_PKG_VERSION")).map_err(text)?,
        })
    }

    fn wishes(&self) -> Wishes {
        Wishes { keeps: self.keeps.clone(), ask: self.settings.ask.clone(), unused_days: self.settings.unused_days }
    }
}

/// What the details on the Clean up page are about.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Topic {
    Kind(usize),
    Held,
    Asleep,
}

/// A project on its way back.
#[derive(Clone, Debug)]
pub struct Waking {
    pub project: PathBuf,
    /// What a person has to allow first. Without it, it runs.
    pub ask: Option<Needs>,
    /// The last thing its package manager said.
    pub says: String,
}

/// One line of the long list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Entry {
    Kind(usize),
    Project(usize),
    Row(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    This,
    Project,
    Kind,
}

/// The long list on "Look inside".
pub struct List {
    /// The groups that are open: names of kinds, and folders of projects.
    pub open: HashSet<String>,
    pub by_age: bool,
    pub by_project: bool,
    pub bundles: Rc<Vec<Bundle>>,
    pub entries: Rc<Vec<Entry>>,
    pub at: usize,
    pub scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    pub scope: Scope,
    pub until: Until,
    /// What is inside the folder in view. `None` while it is being measured.
    pub parts: Option<(PathBuf, Option<Arc<Vec<Part>>>)>,
    /// Folders measured a moment ago, so going back to one does not measure it again. A build can
    /// change them, so these do not count for long, and a new scan or a cleanup forgets them all.
    pub measured: moka::sync::Cache<PathBuf, Arc<Vec<Part>>>,
}

pub struct Shell {
    pub env: Env,
    /// The small one that belongs to the icon.
    pub is_panel: bool,
    pub theme: Theme,
    pub page: Page,
    pub inside: bool,
    pub model: Model,
    pub known: Known,
    pub map: Map,
    pub place: Place,
    pub lights: Rc<RefCell<Lights>>,
    /// The map is out of date, but tiles are still leaving it.
    late: bool,
    /// The tile that the pointer or the keyboard is on.
    pub over: Option<usize>,
    /// Free and total bytes of the disk with the home folder.
    pub disk: (u64, u64),
    pub scanned: Option<u64>,
    /// The last scan was read, or there is none.
    pub loaded: bool,
    pub phase: Phase,
    pub looking: Option<Looking>,
    /// A scan that came in, until the rows made from it are ready to show.
    newest: Option<Arc<Report>>,
    /// How many times the rows were worked out again. Only the last one counts.
    builds: u64,
    /// What the last scan came to, said for a moment after it ends.
    pub said: Option<SharedString>,
    /// What someone asked for that takes a moment, so its button can say so and nobody asks twice.
    pub pending: Option<Pending>,
    /// Why something on hold could not be put back or deleted. It is said in its own line.
    pub hold_problem: Option<(i64, String)>,
    /// How far the newer version is, after someone asked for it.
    pub updating: Option<Updating>,
    job: Option<Job>,
    pub fates: HashMap<PathBuf, Fate>,
    pub problem: Option<String>,
    pub topic: Topic,
    /// The project that someone may put to sleep, while they read what goes.
    pub sleepy: Option<PathBuf>,
    pub waking: Option<Waking>,
    pub hover: Option<usize>,
    /// What the pointer is on right now. The page answers to it once it rests there.
    aim: Aim,
    rest: Option<Task<()>>,
    pub list: List,
    pub find: Entity<Input>,
    pub add: Entity<Input>,
    pub question: Entity<Input>,
    /// What someone types to go somewhere.
    pub command: Entity<Input>,
    /// The line of that menu that Enter would use, while it is open.
    pub palette: Option<usize>,
    /// Where the keyboard was before the menu opened.
    pub before: Option<FocusHandle>,
    /// What was put on the clipboard a moment ago.
    pub copied: Option<SharedString>,
    pub answer: Option<Result<Table, String>>,
    /// Worktrees that a person ticked or unticked on their page.
    pub trees_flipped: HashSet<PathBuf>,
    pub stats: Option<Rc<Stats>>,
    pub month: Option<usize>,
    /// Which of the times in `stats::BACK` to compare with.
    pub back: usize,
    pub day: Option<usize>,
    pub agent: Option<bool>,
    beating: bool,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

/// A newer version on its way here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Updating {
    Running,
    /// The new programs are in place. This window is still the old one.
    Installed,
    Failed(String),
}

/// Work that takes a moment and has no progress of its own to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pending {
    /// Something on hold is put back, or deleted now.
    Hold { id: i64, put_back: bool },
    /// The background part is turned on or off.
    Agent { on: bool },
}

/// What the pointer can be on, when more than its own colour answers to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Aim {
    #[default]
    Nothing,
    /// By what it says, because the map may change in the meantime.
    Tile(SharedString),
    Kind(usize),
    Day(usize),
    Month(usize),
}

/// Turn a method into something a button can call.
pub fn on(cx: &Context<Shell>, act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Click {
    Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| act(this, window, cx)))
}

impl Shell {
    pub fn new(env: Env, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Read before the first picture, so the window never opens in the wrong colours.
        let settings = env.store().and_then(|s| s.settings().map_err(|e| e.to_string())).unwrap_or_default();
        force(settings.shade, cx);
        let theme = Theme::of(settings.shade, window.appearance());
        let find = cx.new(|cx| Input::new("Find a folder or project", "Find a folder or project", false, theme, cx));
        let add = cx.new(|cx| Input::new("Folder or pattern to keep", "~/code/my-project/**", true, theme, cx));
        let question = cx.new(|cx| Input::new("Question in SQL", "SELECT …", true, theme, cx));
        question.update(cx, |q, cx| q.set(crate::stats::QUESTION, cx));
        let command = cx.new(|cx| Input::new("Go to", "A page, a project, a tool", false, theme, cx));
        let watch = vec![
            // A button can be gone after it was used. Without this, the keys would go nowhere.
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.observe_window_appearance(window, |this, window, cx| this.set_theme(Theme::of(this.known.settings.shade, window.appearance()), cx)),
            cx.subscribe(&find, |this, _, typed, cx| {
                if matches!(typed, Typed::Changed) {
                    this.list_again(cx);
                }
            }),
            cx.subscribe(&add, |this, input, typed, cx| {
                if matches!(typed, Typed::Entered) {
                    let text = input.read(cx).text().to_owned();
                    this.keep_text(&text, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&command, window, |this, _, typed, window, cx| match typed {
                Typed::Changed => {
                    this.palette = this.palette.map(|_| 0);
                    cx.notify();
                }
                Typed::Entered => {
                    if let Some(at) = this.palette {
                        this.run_command(at, window, cx);
                    }
                }
            }),
            cx.subscribe(&question, |this, _, typed, cx| {
                if matches!(typed, Typed::Entered) {
                    this.ask_history(cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            env,
            is_panel: false,
            theme,
            page: Page::Clean,
            inside: false,
            model: Model::default(),
            known: Known { settings, ..Known::default() },
            map: Map::default(),
            place: Place::default(),
            lights: Rc::default(),
            late: false,
            over: None,
            disk: (0, 0),
            scanned: None,
            loaded: false,
            phase: Phase::Ready,
            looking: None,
            newest: None,
            builds: 0,
            said: None,
            hold_problem: None,
            updating: None,
            pending: None,
            job: None,
            fates: HashMap::new(),
            problem: None,
            topic: Topic::Kind(0),
            sleepy: None,
            waking: None,
            hover: None,
            aim: Aim::Nothing,
            rest: None,
            list: List {
                open: HashSet::new(),
                by_age: false,
                by_project: false,
                bundles: Rc::default(),
                entries: Rc::default(),
                at: 0,
                scroll: UniformListScrollHandle::new(),
                focus: cx.focus_handle().tab_stop(true),
                scope: Scope::This,
                until: Until::Forever,
                parts: None,
                measured: moka::sync::Cache::builder().max_capacity(500).time_to_live(Duration::from_secs(120)).build(),
            },
            find,
            add,
            question,
            command,
            palette: None,
            before: None,
            copied: None,
            answer: None,
            trees_flipped: HashSet::new(),
            stats: None,
            month: None,
            back: 1,
            day: None,
            agent: None,
            beating: false,
            focus,
            _watch: watch,
        };
        this.disk = bb_platform::free_space(&this.env.home).unwrap_or((0, 0));
        this.start(cx);
        this.listen(window, cx);
        this
    }

    /// The small one. It goes away when someone clicks elsewhere, unless it is cleaning.
    pub fn panel(env: Env, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(env, window, cx);
        this.is_panel = true;
        this._watch.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && !this.is_busy() {
                cx.quit();
            }
        }));
        this
    }

    /// Come to the front when Byebytes is started again.
    fn listen(&self, window: &Window, cx: &Context<Self>) {
        let ask = self.env.data.join(crate::start::ASK);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                if !ask.exists() {
                    continue;
                }
                let word = std::fs::read_to_string(&ask).unwrap_or_default();
                let _ = std::fs::remove_file(&ask);
                let shown = this.update_in(cx, |this, window, cx| {
                    if this.is_panel {
                        return;
                    }
                    if let Some((page, _)) = Page::ALL.iter().find(|(p, _)| p.word() == word) {
                        this.go(*page, cx);
                    }
                    cx.activate(true);
                    window.activate_window();
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for input in [&self.find, &self.add, &self.question, &self.command] {
            input.update(cx, |input, cx| {
                input.theme = theme;
                cx.notify();
            });
        }
        cx.notify();
    }

    pub fn choose_shade(&mut self, shade: Shade, window: &Window, cx: &mut Context<Self>) {
        self.known.settings.shade = shade;
        force(shade, cx);
        self.set_theme(Theme::of(shade, window.appearance()), cx);
        // Only this one, because the command line may have changed the rest. And not as a new
        // schedule: after one of those, the agent skips a cleanup that is due.
        let saved = self.env.store().and_then(|store| {
            let save = || store.save_settings(&Settings { shade, ..store.settings()? });
            save().map_err(|e| e.to_string())
        });
        if let Err(e) = saved {
            self.problem = Some(e);
        }
    }

    /// Show the last scan at once, then look again if it is old.
    fn start(&mut self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        let read = cx.background_executor().spawn(async move {
            let known = Known::read(&env)?;
            let file = env.data.join("report.json");
            let scanned = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|t| t.as_secs());
            let report: Option<Report> = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok());
            let model = report.map(|r| Model::new(Arc::new(r), &env.rules, &known.wishes(), &env.home));
            Ok::<_, String>((known, model, scanned))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                this.loaded = true;
                match read {
                    Ok((known, model, scanned)) => {
                        this.known = known;
                        let fresh = model.is_some() && scanned.is_some_and(|t| now().saturating_sub(t) < STALE);
                        if let Some(model) = model {
                            this.scanned = scanned;
                            this.set_model(model, cx);
                        }
                        // The panel shows what is known. The agent looks every hour anyway.
                        if !fresh && !(this.is_panel && this.scanned.is_some()) {
                            this.look(cx);
                        }
                    }
                    Err(e) => this.problem = Some(e),
                }
                this.lay_out(cx);
                cx.notify();
            });
        })
        .detach();
        self.read_agent(cx);
    }

    fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        self.model = model;
        let is_there = match self.topic {
            Topic::Kind(k) => k < self.model.kinds.len(),
            Topic::Held => !self.known.held.is_empty(),
            Topic::Asleep => !self.known.asleep.is_empty(),
        };
        if !is_there {
            self.topic = Topic::Kind(0);
        }
        self.list.bundles = Rc::new(self.model.bundles());
        self.lay_out(cx);
        self.list_again(cx);
    }

    /// Draw the map again. Tiles that are leaving do that first.
    pub fn lay_out(&mut self, cx: &mut Context<Self>) {
        self.late = matches!(self.phase, Phase::Cleaning(_)) || self.map.is_leaving();
        if self.late {
            return;
        }
        // Nothing is known for the first few milliseconds, and nothing is better than a flash of something wrong.
        if !self.loaded {
            return;
        }
        let removed = if let Phase::Done(done) = &self.phase { done.removed } else { 0 };
        let rest = Rest { held: &self.known.held, removed, free: self.disk.0, home: &self.env.home };
        let new = Map::new(&self.model, &rest);
        let new = if cx.reduce_motion() { new } else { new.after(&self.map) };
        let over = self.over.and_then(|i| self.map.tiles.get(i)).map(|t| t.says.clone());
        self.map = new;
        self.over = over.and_then(|says| self.map.tiles.iter().position(|t| t.says == says));
        if self.map.is_moving() {
            self.beat(cx);
        }
    }

    /// Someone moved the pointer. A page full of things that change when it only passes through would flicker,
    /// so nothing happens before it rests. That goes for leaving too, or every gap between two tiles would show.
    pub fn aim(&mut self, at: Aim, cx: &mut Context<Self>) {
        if self.aim == at {
            return;
        }
        // Along a curve there is nothing to flicker, so the line stays with the pointer.
        let follows = matches!((&self.aim, &at), (Aim::Day(_), Aim::Day(_)));
        self.aim = at;
        if follows {
            if self.rest.is_none() {
                self.look_now(cx);
            }
            return;
        }
        self.rest = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| this.look_now(cx));
        }));
    }

    /// The pointer came to this, or left it. When it is on something else already, leaving says nothing new.
    pub fn aim_if(&mut self, over: bool, at: Aim, cx: &mut Context<Self>) {
        if over {
            self.aim(at, cx);
        } else if self.aim == at {
            self.aim(Aim::Nothing, cx);
        }
    }

    /// Answer to what the pointer is on, without waiting any longer.
    pub fn look_now(&mut self, cx: &mut Context<Self>) {
        self.rest = None;
        (self.hover, self.over, self.day, self.month) = (None, None, None, None);
        match &self.aim {
            Aim::Nothing => {}
            Aim::Tile(says) => {
                self.over = self.map.tiles.iter().position(|t| t.says == *says);
                self.hover = self.over.and_then(|i| self.map.tiles.get(i)).and_then(|t| t.kind);
            }
            Aim::Kind(kind) => (self.topic, self.hover) = (Topic::Kind(*kind), Some(*kind)),
            Aim::Day(day) => self.day = Some(*day),
            Aim::Month(month) => self.month = Some(*month),
        }
        cx.notify();
    }

    /// Point at a tile at once, as the keyboard does.
    pub fn point_at(&mut self, tile: Option<usize>, cx: &mut Context<Self>) {
        self.aim = tile.and_then(|i| self.map.tiles.get(i)).map_or(Aim::Nothing, |t| Aim::Tile(t.says.clone()));
        self.look_now(cx);
    }

    /// Another page, or a cleanup. What the pointer was on is gone.
    fn look_away(&mut self) {
        (self.aim, self.rest) = (Aim::Nothing, None);
        (self.hover, self.over, self.day, self.month) = (None, None, None, None);
    }

    /// Leave out what a tile stands for, or take it along. What cannot be ticked is explained below the map.
    pub fn flip_tile(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tile) = self.map.tiles.get(i).cloned() else { return };
        if self.is_busy() || self.late {
            return;
        }
        if let Some(kind) = tile.kind {
            self.topic = Topic::Kind(kind);
        }
        match tile.state {
            State::Free => return,
            State::Held => self.topic = Topic::Held,
            State::Kept => {}
            State::Staying if tile.kind.is_none() && tile.needs_a_look() => {
                // Nobody ticks many of these at once without seeing them.
                if let Some(row) = tile.rows.first().and_then(|r| self.model.rows.get(*r)) {
                    self.look_inside(row.kind, tile.rows.first().copied(), window, cx);
                }
            }
            State::Going | State::Staying => {
                self.model.flip_rows(&tile.rows);
                self.lay_out(cx);
            }
        }
        cx.notify();
    }

    /// Work out everything again after a wish changed, away from the drawing.
    pub fn wishes_changed(&mut self, keep_ticks: bool, cx: &mut Context<Self>) {
        // From the newest scan, which may not be on the screen yet.
        let (env, report) = (self.env.clone(), self.newest.clone().unwrap_or_else(|| self.model.report.clone()));
        self.builds += 1;
        let build = self.builds;
        let work = cx.background_executor().spawn(async move {
            let known = Known::read(&env)?;
            let model = Model::new(report, &env.rules, &known.wishes(), &env.home);
            Ok::<_, String>((known, model))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                // A later one is on its way, and knows more.
                if this.builds != build {
                    return;
                }
                match done {
                    Ok((known, mut model)) => {
                        this.known = known;
                        if keep_ticks {
                            model.keep_ticks(&this.model);
                        }
                        model.set_fate(&this.fates);
                        this.newest = None;
                        this.set_model(model, cx);
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Change something in the history file, then show what that means.
    pub fn change(&mut self, change: impl FnOnce(&Store) -> bb_store::Result<()>, keep_ticks: bool, cx: &mut Context<Self>) {
        match self.env.store().and_then(|s| change(&s).map_err(|e| e.to_string())) {
            Ok(()) => self.wishes_changed(keep_ticks, cx),
            Err(e) => self.problem = Some(e),
        }
        cx.notify();
    }

    pub fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let mut settings = self.known.settings.clone();
        change(&mut settings);
        // Only a new schedule tells the agent to wait for the next time. Anything else, such as which
        // messages to show, must not make it skip a cleanup that is due.
        let is_new_schedule = (settings.clean, settings.hour) != (self.known.settings.clean, self.known.settings.hour);
        self.known.settings = settings.clone();
        self.change(
            move |store| {
                store.save_settings(&settings)?;
                if is_new_schedule { store.set_mark("settings", now()) } else { Ok(()) }
            },
            true,
            cx,
        );
    }

    pub fn keep(&mut self, keep: Keep, until: Until, cx: &mut Context<Self>) {
        self.change(move |store| store.keep(&keep, until).map(|_| ()), true, cx);
    }

    pub fn stop_keeping(&mut self, keep: Keep, cx: &mut Context<Self>) {
        self.change(move |store| store.stop_keeping(&keep).map(|_| ()), true, cx);
    }

    pub fn keep_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(keep) = bb_engine::keep::read(text, &self.env.home) {
            self.add.update(cx, |input, cx| input.set("", cx));
            self.keep(keep, Until::Forever, cx);
        }
    }

    // Jobs

    pub fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Cleaning(_)) || self.waking.as_ref().is_some_and(|w| w.ask.is_none())
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() || self.looking.is_some() {
            return;
        }
        match Job::start(&self.env.program, &["work", "look"], None) {
            Ok(job) => {
                self.job = Some(job);
                self.looking = Some(Looking::start(if self.scanned.is_some() { Before::of(&self.model.report) } else { Before::default() }));
                (self.problem, self.said) = (None, None);
                self.beat(cx);
            }
            Err(e) => self.problem = Some(e),
        }
        cx.notify();
    }

    pub fn clean(&mut self, cx: &mut Context<Self>) {
        let (items, worktrees) = self.model.going();
        self.remove(Ticked { items, worktrees }, cx);
    }

    pub fn remove(&mut self, ticked: Ticked, cx: &mut Context<Self>) {
        self.remove_with(ticked, &["work", "chosen"], cx);
    }

    fn remove_with(&mut self, ticked: Ticked, args: &[&str], cx: &mut Context<Self>) {
        if self.is_busy() || ticked.items.is_empty() && ticked.worktrees.is_empty() {
            return;
        }
        self.stop_looking();
        let started = serde_json::to_string(&ticked).map_err(|e| e.to_string()).and_then(|t| Job::start(&self.env.program, args, Some(t)));
        match started {
            Ok(job) => {
                self.job = Some(job);
                self.phase = Phase::Cleaning(Done { free_before: self.disk.0, ..Done::default() });
                self.problem = None;
                self.page = Page::Clean;
                self.inside = false;
                self.look_away();
                self.map.expect(&self.model);
                self.beat(cx);
            }
            Err(e) => self.problem = Some(e),
        }
        cx.notify();
    }

    /// Someone does not want to wait for the scan. What the last one found stays.
    pub fn stop_look(&mut self, cx: &mut Context<Self>) {
        if self.looking.is_some() {
            self.stop_looking();
            self.say("Stopped looking", cx);
        }
    }

    /// Say something in the bar at the top, for a moment.
    fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        self.said = Some(text.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = this.update(cx, |this, cx| {
                if this.said.as_ref() == Some(&text) {
                    this.said = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The answer of a scan that is still running would be about files that are gone.
    fn stop_looking(&mut self) {
        if self.looking.take().is_some()
            && let Some(job) = self.job.take()
        {
            job.stop();
        }
    }

    // Projects that sleep

    /// Everything in a project that a build or an install makes again.
    pub fn sleeps(&self, project: &Path) -> Vec<&Row> {
        let again = |row: &Row| {
            let kind = self.model.kinds.get(row.kind);
            kind.is_some_and(|k| !k.tool_only && matches!(k.group, Group::Rebuild | Group::Download)) && matches!(row.from, From::Item(_))
        };
        self.model.rows.iter().filter(|r| r.fate == Fate::Free && r.path.starts_with(project) && again(r)).collect()
    }

    pub fn put_to_sleep(&mut self, project: &Path, cx: &mut Context<Self>) {
        let of = |row: &Row| if let From::Item(i) = row.from { self.model.report.items.get(i).cloned() } else { None };
        let items = self.sleeps(project).into_iter().filter_map(of).collect();
        self.sleepy = None;
        match project.to_str() {
            Some(name) => self.remove_with(Ticked { items, worktrees: vec![] }, &["work", "chosen", "--sleep", name], cx),
            None => self.problem = Some("The name of this folder cannot be written as text.".into()),
        }
    }

    /// Find out what a project needs. It runs only if someone allowed exactly that before.
    pub fn wake(&mut self, project: PathBuf, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let (program, asked) = (self.env.program.clone(), project.clone());
        let work = cx.background_executor().spawn(async move {
            let text = ask(&program, &["work", "needs", &asked.to_string_lossy()])?;
            serde_json::from_str::<Needs>(&text).map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let needs = work.await;
            let _ = this.update(cx, |this, cx| {
                match needs {
                    Ok(needs) if needs.agreed || needs.steps.is_empty() => this.run_wake(project, needs.commands, cx),
                    Ok(needs) => this.waking = Some(Waking { project, ask: Some(needs), says: String::new() }),
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_wake(&mut self, project: PathBuf, commands: String, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.stop_looking();
        match Job::start(&self.env.program, &["work", "wake", &project.to_string_lossy()], Some(commands)) {
            Ok(job) => {
                self.job = Some(job);
                self.waking = Some(Waking { project, ask: None, says: String::new() });
                self.problem = None;
                self.beat(cx);
            }
            Err(e) => self.problem = Some(e),
        }
        cx.notify();
    }

    /// Read what a job says, as long as one runs.
    fn beat(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.beating, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                let go_on = this.update(cx, |this, cx| {
                    let news = this.job.as_ref().map(Job::news).unwrap_or_default();
                    if !news.is_empty() || this.map.is_moving() {
                        cx.notify();
                    }
                    for one in news {
                        this.hear(one, cx);
                    }
                    if this.late && !matches!(this.phase, Phase::Cleaning(_)) && !this.map.is_leaving() {
                        this.lay_out(cx);
                        cx.notify();
                    }
                    let go_on = this.job.is_some() || this.map.is_moving();
                    this.beating = go_on;
                    go_on
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Line(line) => match *line {
                Line::Progress { folders, files, step } => {
                    if let Some(looking) = &mut self.looking {
                        looking.hear(folders, files, step);
                    }
                }
                Line::Says(text) => {
                    if let Some(waking) = &mut self.waking {
                        waking.says = text;
                    }
                }
                Line::Report(report) => self.new_report(*report, cx),
                Line::Removed { path, frees } => self.went(path, frees, Fate::Gone, cx),
                Line::Held { path, frees } => self.went(path, frees, Fate::Held, cx),
                Line::Left { path, reason } => {
                    if let Phase::Cleaning(done) = &mut self.phase {
                        done.left.push((path, reason));
                    }
                }
            },
            News::End(result) => {
                self.job = None;
                self.looking = None;
                if self.waking.as_ref().is_some_and(|w| w.ask.is_none()) {
                    self.waking = None;
                    self.wishes_changed(true, cx);
                    if result.is_ok() {
                        // Some of it is there again, so the last scan is out of date.
                        self.look(cx);
                    }
                }
                if let Phase::Cleaning(done) = std::mem::take(&mut self.phase) {
                    self.phase = Phase::Done(done);
                    self.disk = bb_platform::free_space(&self.env.home).unwrap_or(self.disk);
                    self.answer = None;
                    self.forget_stats(cx);
                    if self.page == Page::Stats {
                        self.ask_history(cx);
                    }
                    self.wishes_changed(true, cx);
                }
                if let Err(e) = result {
                    self.problem = Some(e);
                }
            }
        }
    }

    fn went(&mut self, path: PathBuf, frees: u64, fate: Fate, cx: &App) {
        if let Phase::Cleaning(done) = &mut self.phase {
            if fate == Fate::Held {
                done.held += frees
            } else {
                done.removed += frees
            }
            self.disk.0 = bb_platform::free_space(&self.env.home).map_or(self.disk.0, |d| d.0);
            let one = HashMap::from([(path.clone(), fate)]);
            self.model.set_fate(&one);
            self.list.measured.invalidate(&path);
            self.map.went(&path, cx.reduce_motion());
            self.fates.insert(path, fate);
        }
    }

    /// A scan came in. Public so that a test can hand one over without running the program.
    #[doc(hidden)]
    pub fn new_report(&mut self, report: Report, cx: &mut Context<Self>) {
        self.list.measured.invalidate_all();
        // Someone who asked to look again wants to know what came of it, also when that is nothing.
        if self.scanned.is_some() {
            let all = |r: &Report| r.items.iter().map(|i| i.size.frees).chain(r.worktrees.iter().filter(|w| w.finished).map(|w| w.size.frees)).sum::<u64>();
            let (before, after) = (all(self.newest.as_deref().unwrap_or(&self.model.report)), all(&report));
            let says = match after.abs_diff(before) {
                change if change < NOTHING_NEW => "Looked again, and nothing changed".into(),
                change if after > before => format!("Looked again, and found {} more", crate::words::size(change)),
                change => format!("Looked again: {} less", crate::words::size(change)),
            };
            self.say(says, cx);
        }
        // The rows on the screen say where they are in the scan they came from. So the new scan waits
        // here until its own rows are ready, and both change at once. Swapping only the scan would let a
        // click in between pick other folders than the ones that are ticked.
        self.newest = Some(Arc::new(report));
        self.fates.clear();
        self.phase = Phase::Ready;
        self.scanned = Some(now());
        self.disk = bb_platform::free_space(&self.env.home).unwrap_or(self.disk);
        self.forget_stats(cx);
        let first = self.model.rows.is_empty();
        self.wishes_changed(!first, cx);
    }

    /// The numbers from the history are out of date. Read them again if someone is looking at them.
    fn forget_stats(&mut self, cx: &mut Context<Self>) {
        self.stats = None;
        if matches!(self.page, Page::Stats | Page::Schedule) {
            self.read_stats(cx);
        }
    }

    /// Put something on hold back, or delete it now.
    pub fn end_hold(&mut self, id: i64, put_back: bool, cx: &mut Context<Self>) {
        // Deleting a large folder takes a while. A second click would ask for something that is gone by then.
        if self.pending.is_some() {
            return;
        }
        self.pending = Some(Pending::Hold { id, put_back });
        self.hold_problem = None;
        cx.notify();
        let program = self.env.program.clone();
        let work = cx.background_executor().spawn(async move {
            let id = id.to_string();
            if put_back { ask(&program, &["restore", &id]) } else { ask(&program, &["drop", &id, "--yes"]) }
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                // Beside the button that was pressed, where someone is looking, and in the words of that button.
                this.hold_problem = done.err().map(|why| (id, crate::words::sentence(&why).replace("Restore it", "Put it back")));
                this.disk = bb_platform::free_space(&this.env.home).unwrap_or(this.disk);
                this.forget_stats(cx);
                if put_back {
                    // It is there again, so the last scan is out of date.
                    this.look(cx);
                }
                this.wishes_changed(true, cx);
            });
        })
        .detach();
    }

    /// Download the newer version, and put it in the place of this one.
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        if self.updating == Some(Updating::Running) {
            return;
        }
        self.updating = Some(Updating::Running);
        cx.notify();
        let program = self.env.program.clone();
        let work = cx.background_executor().spawn(async move { ask(&program, &["work", "install", "--reopen"]) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                this.updating = Some(match done {
                    Ok(said) if said.contains("\"installed\"") => Updating::Installed,
                    // The installer on Windows closes this window in a moment, and opens the new one.
                    Ok(_) => Updating::Running,
                    Err(why) => Updating::Failed(why.trim_end_matches('.').to_owned()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn read_agent(&mut self, cx: &mut Context<Self>) {
        self.agent_command("status", cx);
    }

    pub fn agent_command(&mut self, what: &'static str, cx: &mut Context<Self>) {
        if what != "status" {
            if self.pending.is_some() {
                return;
            }
            self.pending = Some(Pending::Agent { on: what == "on" });
            cx.notify();
        }
        let program = self.env.program.clone();
        let work = cx.background_executor().spawn(async move { ask(&program, &["agent", what]).and_then(|_| ask(&program, &["agent", "status"])) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                if what != "status" {
                    this.pending = None;
                }
                match done {
                    Ok(text) => this.agent = Some(text.contains("is on")),
                    Err(e) if what != "status" => this.problem = Some(e),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    // The long list

    pub fn list_again(&mut self, cx: &mut Context<Self>) {
        let found = self.model.search(self.find.read(cx).text());
        let mut entries = vec![];
        let groups: Vec<(Entry, Vec<usize>)> = if self.list.by_project {
            self.list.bundles.iter().enumerate().map(|(i, b)| (Entry::Project(i), b.rows.clone())).collect()
        } else {
            self.model.kinds.iter().enumerate().map(|(i, k)| (Entry::Kind(i), k.rows.clone().collect())).collect()
        };
        for (group, mut rows) in groups {
            rows.retain(|r| found.as_ref().is_none_or(|f| f.contains(r)));
            if rows.is_empty() {
                continue;
            }
            entries.push(group);
            if found.is_some() || self.is_open(group) {
                if self.list.by_age {
                    rows.sort_by_key(|r| self.model.rows.get(*r).and_then(|r| r.changed));
                }
                entries.extend(rows.into_iter().map(Entry::Row));
            }
        }
        self.list.entries = Rc::new(entries);
        self.list.at = self.list.at.min(self.list.entries.len().saturating_sub(1));
        if self.inside {
            self.measure(cx);
        }
        cx.notify();
    }

    /// What a group is remembered by, so it stays open after a new scan.
    fn key_of(&self, group: Entry) -> Option<String> {
        match group {
            Entry::Kind(kind) => self.model.kinds.get(kind).map(|k| k.name.clone()),
            Entry::Project(at) => self.list.bundles.get(at).map(|b| b.project.as_ref().map_or("shared".into(), |p| p.display().to_string())),
            Entry::Row(_) => None,
        }
    }

    pub fn is_open(&self, group: Entry) -> bool {
        self.key_of(group).is_some_and(|key| self.list.open.contains(&key))
    }

    pub fn open_group(&mut self, group: Entry, open: bool, cx: &mut Context<Self>) {
        let Some(name) = self.key_of(group) else { return };
        if open {
            self.list.open.insert(name);
        } else {
            self.list.open.remove(&name);
        }
        self.list_again(cx);
    }

    /// Go to "Look inside", at a kind or one of its rows.
    pub fn look_inside(&mut self, kind: usize, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.inside_by(false, cx);
        self.open_group(Entry::Kind(kind), true, cx);
        self.open_at(Some(row.map_or(Entry::Kind(kind), Entry::Row)), window, cx);
    }

    /// Open the long list, sorted by kind or by project.
    pub fn inside_by(&mut self, project: bool, cx: &mut Context<Self>) {
        (self.page, self.inside) = (Page::Clean, true);
        self.look_away();
        self.find.update(cx, |input, cx| input.set("", cx));
        self.group_by(project, cx);
    }

    pub fn group_by(&mut self, project: bool, cx: &mut Context<Self>) {
        // Stay at the same folder.
        let row = self.list.entries.get(self.list.at).copied().filter(|e| matches!(e, Entry::Row(_)));
        self.list.by_project = project;
        self.list_again(cx);
        let at = self.list.entries.iter().position(|e| Some(*e) == row).unwrap_or(0);
        self.go_to(at, cx);
    }

    /// Go to one line of the long list, and open it if it is a group.
    pub fn open_at(&mut self, entry: Option<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = entry.filter(|e| !matches!(e, Entry::Row(_))) {
            self.open_group(group, true, cx);
        }
        let at = self.list.entries.iter().position(|e| Some(*e) == entry).unwrap_or(0);
        self.go_to(at, cx);
        // Its folders are worth more than the ones above it.
        self.list.scroll.scroll_to_item(self.list.at, gpui::ScrollStrategy::Top);
        window.focus(&self.list.focus, cx);
    }

    pub fn find_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.page, self.inside) = (Page::Clean, true);
        self.look_away();
        window.focus(&gpui::Focusable::focus_handle(&self.find, cx), cx);
        self.go_to(self.list.at, cx);
    }

    /// Put text on the clipboard, and say so for a moment.
    pub fn copy(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.copied = Some(text.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            let _ = this.update(cx, |this, cx| {
                if this.copied.as_ref() == Some(&text) {
                    this.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn go_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.list.at = at.min(self.list.entries.len().saturating_sub(1));
        self.list.scroll.scroll_to_item(self.list.at, gpui::ScrollStrategy::Nearest);
        self.list.scope = Scope::This;
        self.sleepy = None;
        self.measure(cx);
        cx.notify();
    }

    pub fn row_in_view(&self) -> Option<usize> {
        if let Entry::Row(row) = self.list.entries.get(self.list.at)? { Some(*row) } else { None }
    }

    /// Find out what the folder in view is made of.
    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.row_in_view().and_then(|r| self.model.rows.get(r)).map(|r| r.path.clone()) else { return };
        if self.list.parts.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        if let Some(parts) = self.list.measured.get(&path) {
            self.list.parts = Some((path, Some(parts)));
            return;
        }
        self.list.parts = Some((path.clone(), None));
        cx.spawn(async move |this, cx| {
            // Whoever holds an arrow key passes many folders. Only the one they stop at is worth a look.
            cx.background_executor().timer(Duration::from_millis(90)).await;
            let is_wanted = this.read_with(cx, |this, _| this.list.parts.as_ref().is_some_and(|(p, _)| *p == path));
            if !matches!(is_wanted, Ok(true)) {
                return;
            }
            let folder = path.clone();
            let parts = Arc::new(cx.background_executor().spawn(async move { bb_scan::parts(&folder) }).await);
            let _ = this.update(cx, |this, cx| {
                this.list.measured.insert(path.clone(), parts.clone());
                if let Some((now, slot)) = &mut this.list.parts
                    && *now == path
                {
                    *slot = Some(parts);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let at = self.list.at;
        let entry = self.list.entries.get(at).copied();
        match (key, entry) {
            ("down", _) => self.go_to(at + 1, cx),
            ("up", _) => self.go_to(at.saturating_sub(1), cx),
            ("pagedown", _) => self.go_to(at + 15, cx),
            ("pageup", _) => self.go_to(at.saturating_sub(15), cx),
            ("home", _) => self.go_to(0, cx),
            ("end", _) => self.go_to(usize::MAX, cx),
            ("left", Some(Entry::Row(_))) => {
                let above = self.list.entries.get(..at).unwrap_or_default();
                let group = above.iter().rposition(|e| !matches!(e, Entry::Row(_))).unwrap_or(0);
                self.go_to(group, cx);
            }
            ("space", Some(Entry::Kind(kind))) => self.flip_kind(kind, cx),
            ("space", Some(Entry::Project(project))) => self.flip_project(project, cx),
            ("space", Some(Entry::Row(row))) => self.flip_row(row, cx),
            ("right" | "left", Some(group)) => self.open_group(group, key == "right", cx),
            ("enter", Some(group @ (Entry::Kind(_) | Entry::Project(_)))) => self.open_group(group, !self.is_open(group), cx),
            _ => return false,
        }
        true
    }

    pub fn flip_kind(&mut self, kind: usize, cx: &mut Context<Self>) {
        if !self.is_busy() {
            self.model.flip_kind(kind);
            self.lay_out(cx);
            cx.notify();
        }
    }

    pub fn flip_project(&mut self, project: usize, cx: &mut Context<Self>) {
        if !self.is_busy() {
            let rows = self.list.bundles.get(project).map(|b| b.rows.clone()).unwrap_or_default();
            self.model.flip_project(&rows);
            self.lay_out(cx);
            cx.notify();
        }
    }

    pub fn flip_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if !self.is_busy() {
            let on = self.model.rows.get(row).is_some_and(|r| r.ticked);
            self.model.tick(row, !on);
            self.lay_out(cx);
            cx.notify();
        }
    }

    /// Write the paths of every file in a folder to a file of the person's choice.
    pub fn save_file_list(&self, folder: PathBuf, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_new_path(&self.env.home, Some("files.txt"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = asked.await else { return };
            let saved = cx.background_executor().spawn(async move { crate::files::save_list(&folder, &to) }).await;
            let _ = this.update(cx, |this, cx| {
                this.problem = saved.err().map(|e| format!("The list could not be saved: {e}"));
                cx.notify();
            });
        })
        .detach();
    }

    // Stats

    pub fn read_stats(&mut self, cx: &mut Context<Self>) {
        if self.stats.is_some() {
            return;
        }
        let env = self.env.clone();
        let work = cx.background_executor().spawn(async move { Stats::read(&env) });
        cx.spawn(async move |this, cx| {
            let stats = work.await;
            let _ = this.update(cx, |this, cx| {
                match stats {
                    Ok(mut stats) => {
                        stats.end_with(this.disk.0);
                        this.stats = Some(Rc::new(stats));
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn ask_history(&mut self, cx: &mut Context<Self>) {
        let (file, question) = (self.env.file(), self.question.read(cx).text().to_owned());
        let work = cx.background_executor().spawn(async move { bb_store::ask(&file, &question) });
        cx.spawn(async move |this, cx| {
            let answer = work.await;
            let _ = this.update(cx, |this, cx| {
                this.answer = Some(answer);
                cx.notify();
            });
        })
        .detach();
    }

    /// Every removal, as a table other programs can open.
    pub fn export(&self, cx: &mut Context<Self>) {
        let (asked, file) = (cx.prompt_for_new_path(&self.env.home, Some("byebytes.csv")), self.env.file());
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = asked.await else { return };
            let saved = cx.background_executor().spawn(async move { bb_store::export(&file, &to) }).await;
            let _ = this.update(cx, |this, cx| {
                this.problem = saved.err().map(|e| format!("The history could not be saved: {e}"));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        to_top(cx);
        self.palette = None;
        self.page = page;
        self.inside = false;
        self.look_away();
        if matches!(page, Page::Stats | Page::Schedule) {
            self.read_stats(cx);
            if page == Page::Stats && self.answer.is_none() {
                self.ask_history(cx);
            }
        }
        cx.notify();
    }

    fn header(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let hover = t.hover;
        let own_bar = cfg!(target_os = "macos");
        // A small window has room for what matters most.
        let is_small = window.viewport_size().width < px(1100.);
        let free = format!("{} free", crate::words::size(self.disk.0));
        let disk = if is_small { free } else { format!("{free} of {}", crate::words::size(self.disk.1)) };
        let status: SharedString = match (&self.looking, &self.said) {
            (Some(looking), _) if is_small => looking.percent().map_or("Looking".into(), |p| format!("Looking, {p}%")).into(),
            (Some(looking), _) => looking.says().into(),
            (None, Some(said)) if is_small => short(said).into(),
            (None, Some(said)) => said.clone(),
            (None, None) => disk.into(),
        };
        let share = self.looking.map(|l| l.share);
        div()
            .id("header")
            .relative()
            // A line along the bottom edge that fills up while a scan runs, on whichever page someone is.
            .when_some(share, |d, share| {
                d.child(div().absolute().left_0().bottom(px(-1.)).h(px(2.)).w(gpui::relative(share.max(0.01))).bg(t.marks[0]).rounded_r(px(1.)))
            })
            .flex()
            .flex_none()
            .items_center()
            .h(px(54.))
            .gap(px(if is_small { 14. } else { 22. }))
            .px(px(20.))
            // Room for the three window buttons.
            .when(own_bar, |d| d.pl(px(92.)).window_control_area(WindowControlArea::Drag))
            .border_b_1()
            .border_color(t.line)
            .child(
                div().flex().items_center().gap(px(9.)).child(logo(*t)).child(
                    div().id("name").role(Role::Label).aria_label("Byebytes").text_size(px(theme::LEAD)).font_weight(FontWeight::BOLD).child("Byebytes"),
                ),
            )
            .child(div().id("pages").role(Role::TabList).aria_label("Pages").flex().gap(px(4.)).children(Page::ALL.iter().enumerate().map(
                |(i, (page, name))| {
                    let (page, now) = (*page, self.page == *page);
                    control(("page", i), Role::Tab, *name, t)
                        .aria_selected(now)
                        .occlude()
                        .px(px(if is_small { 9. } else { 12. }))
                        .py(px(7.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        // The same weight for all of them, so nothing moves when another one is chosen.
                        .font_weight(FontWeight::MEDIUM)
                        .map(|d| if now { d.bg(hover) } else { d.text_color(t.ink2).child(fade::hover(hover, 8.)) })
                        .on_click(cx.listener(move |this, _, _, cx| this.go(page, cx)))
                        .child(*name)
                },
            )))
            .child(
                div()
                    .id("status")
                    .role(Role::Status)
                    .aria_label(status.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(px(theme::SMALL))
                    .text_color(if self.said.is_some() && self.looking.is_none() { t.ink } else { t.ink2 })
                    .child(status),
            )
            .child({
                // Looking changes nothing, so it can be stopped at any time.
                let (label, is_on) = if self.looking.is_some() { ("Stop", true) } else { ("Look again", !self.is_busy() && self.loaded) };
                let click = on(cx, |this, _, cx| if this.looking.is_some() { this.stop_look(cx) } else { this.look(cx) });
                crate::parts::button("look", label, crate::parts::Look::Small, is_on, t, click).occlude().h(px(26.)).px(px(10.))
            })
            // The keys still open it in a small window.
            .when(!is_small, |d| {
                d.child(
                    control("go-to", Role::Button, "Go to", t)
                        .occlude()
                        .flex_none()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(t.free)
                        .text_size(px(theme::SMALL))
                        .text_color(t.ink2)
                        .cursor_pointer()
                        .child(fade::hover(hover, 6.))
                        .on_click(on(cx, |this, window, cx| this.open_palette(window, cx)))
                        .child(SharedString::from(crate::pages::shortcut("K"))),
                )
            })
            .child(self.shade_picker(cx))
    }

    /// Dark, light, or whatever the computer uses.
    fn shade_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let now = self.known.settings.shade;
        let choices = [(Shade::Dark, "Dark"), (Shade::Light, "Light"), (Shade::Computer, "Same as the computer")];
        div().id("shade").role(Role::RadioGroup).aria_label("Colours").occlude().flex().flex_none().gap(px(2.)).children(choices.into_iter().enumerate().map(
            |(i, (shade, name))| {
                let is_on = shade == now;
                control(("shade", i), Role::RadioButton, name, t)
                    .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
                    .aria_position_in_set(i + 1)
                    .aria_size_of_set(choices.len())
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .map(|d| if is_on { d.bg(t.chosen) } else { d.child(fade::hover(t.hover, 7.)) })
                    .on_click(on(cx, move |this, window, cx| this.choose_shade(shade, window, cx)))
                    .child(shade_icon(shade, if is_on { t.on_chosen } else { t.ink2 }))
            },
        ))
    }

    fn backdrop(&self) -> impl IntoElement {
        div().absolute().inset_0().bg(theme::gradient(180.0, self.theme.ground, self.theme.bg))
    }
}

/// The same message for a small window, where the button beside it already says what was done.
fn short(said: &str) -> String {
    let rest = said.strip_prefix("Looked again, and ").or_else(|| said.strip_prefix("Looked again: ")).unwrap_or(said);
    let rest = rest.strip_prefix("found ").unwrap_or(rest);
    crate::words::sentence(rest)
}

/// Every page starts at its top.
fn to_top(cx: &mut App) {
    cx.default_global::<Follow>().scroll.set_offset(point(px(0.), px(0.)));
}

/// Menus and the edge of the window follow too. Only a Mac can do this.
fn force(shade: Shade, cx: &App) {
    cx.set_window_appearance(match shade {
        Shade::Dark => Some(WindowAppearance::Dark),
        Shade::Light => Some(WindowAppearance::Light),
        Shade::Computer => None,
    });
}

/// A moon, a sun, or a circle that is half full.
fn shade_icon(shade: Shade, color: gpui::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| {
            let at = |x: f32, y: f32| area.origin + point(px(x), px(y));
            let round = |r: f32| point(px(r), px(r));
            let mut line = gpui::PathBuilder::stroke(px(1.5));
            let mut full = gpui::PathBuilder::fill();
            match shade {
                Shade::Dark => {
                    full.move_to(at(9.2, 2.0));
                    full.arc_to(round(6.0), px(0.), true, false, at(14.0, 9.6));
                    full.arc_to(round(5.6), px(0.), false, true, at(9.2, 2.0));
                }
                Shade::Light => {
                    full.move_to(at(4.8, 8.));
                    full.arc_to(round(3.2), px(0.), true, true, at(11.2, 8.));
                    full.arc_to(round(3.2), px(0.), true, true, at(4.8, 8.));
                    for i in 0..8u8 {
                        let (sin, cos) = (f32::from(i) * std::f32::consts::FRAC_PI_4).sin_cos();
                        line.move_to(at(8. + 5.2 * cos, 8. + 5.2 * sin));
                        line.line_to(at(8. + 6.9 * cos, 8. + 6.9 * sin));
                    }
                }
                Shade::Computer => {
                    full.move_to(at(8., 2.2));
                    full.arc_to(round(5.8), px(0.), true, true, at(8., 13.8));
                    line.move_to(at(8., 2.2));
                    line.arc_to(round(5.8), px(0.), true, false, at(8., 13.8));
                }
            }
            for path in [full.build(), line.build()].into_iter().flatten() {
                window.paint_path(path, color);
            }
        },
    )
    .flex_none()
    .size(px(16.))
}

/// Four blocks, one of them leaving. The same as on the icon.
fn logo(t: Theme) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| {
            let mut block = |x: f32, y: f32, color| {
                let area = gpui::Bounds::new(area.origin + point(px(x), px(y)), size(px(6.), px(6.)));
                window.paint_quad(gpui::quad(area, px(1.6), color, px(0.), gpui::transparent_black(), gpui::BorderStyle::default()));
            };
            for (x, y) in [(1., 8.), (8., 8.), (1., 15.), (8., 15.)] {
                block(x, y, t.ink);
            }
            // Tilted, so it is drawn as a shape.
            let (cx, cy, r) = (17.0f32, 4.0f32, 14f32.to_radians());
            let corner = |x: f32, y: f32| area.origin + point(px(cx + x * r.cos() - y * r.sin()), px(cy + x * r.sin() + y * r.cos()));
            let mut path = gpui::PathBuilder::fill();
            path.add_polygon(&[corner(-3., -3.), corner(3., -3.), corner(3., 3.), corner(-3., 3.)], true);
            if let Ok(path) = path.build() {
                window.paint_path(path, t.marks[0]);
            }
        },
    )
    .flex_none()
    .size(px(22.))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let page = match self.page {
            _ if self.is_panel => self.panel_page(cx).into_any_element(),
            Page::Clean if self.inside => self.inside_page(window, cx).into_any_element(),
            Page::Clean => self.clean_page(window, cx).into_any_element(),
            Page::Keep => self.keep_page(cx).into_any_element(),
            Page::Worktrees => self.worktrees_page(cx).into_any_element(),
            Page::Stats => self.stats_page(cx).into_any_element(),
            Page::Schedule => self.schedule_page(cx).into_any_element(),
            Page::Rules => self.rules_page(window, cx).into_any_element(),
        };
        let go = |page: Page| move |this: &mut Self, cx: &mut Context<Self>| this.go(page, cx);
        let (p1, p2, p3, p4, p5, p6) = (go(Page::Clean), go(Page::Keep), go(Page::Worktrees), go(Page::Stats), go(Page::Schedule), go(Page::Rules));
        div()
            .id("window")
            .role(Role::Application)
            .aria_label("Byebytes")
            .track_focus(&self.focus)
            // Tab stays inside the menu while it is open.
            .on_action(cx.listener(|this, _: &NextStop, window, cx| if this.palette.is_some() { this.next_command(true, cx) } else { window.focus_next(cx) }))
            .on_action(cx.listener(|this, _: &LastStop, window, cx| if this.palette.is_some() { this.next_command(false, cx) } else { window.focus_prev(cx) }))
            .on_action(cx.listener(|this, _: &GoTo, window, cx| {
                if !this.close_palette(window, cx) {
                    this.open_palette(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Back, window, cx| {
                if this.close_palette(window, cx) {
                    return;
                }
                if this.is_panel && !this.is_busy() {
                    cx.quit();
                }
                this.problem = None;
                this.inside = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.close_palette(window, cx);
                if !this.is_panel {
                    this.find_folder(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &LookAgain, _, cx| this.look(cx)))
            .on_action(|_: &CloseWindow, window: &mut Window, _: &mut App| window.remove_window())
            .on_action(cx.listener(move |this, _: &Page1, _, cx| p1(this, cx)))
            .on_action(cx.listener(move |this, _: &Page2, _, cx| p2(this, cx)))
            .on_action(cx.listener(move |this, _: &Page3, _, cx| p3(this, cx)))
            .on_action(cx.listener(move |this, _: &Page4, _, cx| p4(this, cx)))
            .on_action(cx.listener(move |this, _: &Page5, _, cx| p5(this, cx)))
            .on_action(cx.listener(move |this, _: &Page6, _, cx| p6(this, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.ink)
            .font_family(theme::ui())
            .font_features(gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .text_size(px(theme::TEXT))
            .line_height(px(22.))
            .child(self.backdrop())
            .when(self.is_panel, |d| d.rounded(px(14.)).overflow_hidden().border_1().border_color(t.line))
            .when(!self.is_panel, |d| d.child(self.header(window, cx)))
            .children(self.problem.clone().map(|text| self.trouble(text, cx)))
            .child(div().relative().flex_1().min_h_0().w_full().child(page))
            .children(self.palette.map(|at| self.palette_box(at, cx)))
    }
}

impl Shell {
    /// Something went wrong. Say what, and let it be closed.
    fn trouble(&self, text: String, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .id("trouble")
            .role(Role::Alert)
            .aria_label(SharedString::from(text.clone()))
            .flex()
            .items_center()
            .gap(px(16.))
            .mx(px(28.))
            .mt(px(16.))
            .px(px(16.))
            .py(px(10.))
            .rounded(px(12.))
            .bg(t.solid)
            .border_1()
            .border_color(t.mark(2))
            .child(div().flex_1().min_w_0().child(SharedString::from(text)))
            .child(crate::parts::button(
                "close-trouble",
                "Close",
                crate::parts::Look::Small,
                true,
                t,
                on(cx, |this, _, cx| {
                    this.problem = None;
                    cx.notify();
                }),
            ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_small_window_says_it_shorter() {
        assert_eq!(super::short("Looked again, and nothing changed"), "Nothing changed");
        assert_eq!(super::short("Looked again, and found 2.1 GB more"), "2.1 GB more");
        assert_eq!(super::short("Looked again: 340 MB less"), "340 MB less");
        assert_eq!(super::short("Stopped looking"), "Stopped looking");
        assert_eq!(super::short(""), "");
    }
}
