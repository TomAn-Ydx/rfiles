//! Status Center: in-app progress for copy/move/delete with cancel (Files' "StatusCenter").
//! Work runs on its own thread; progress is throttled before it reaches the UI.

use crate::t;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc;
use gpui_kit::assets::IconName as L;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rf_linux::fileops::{self, Tracker, Transfer, WorkUnit};

use crate::speed_chart::{self, Sample};
use crate::theme::{self, Palette};

#[derive(Clone, PartialEq)]
pub enum OpPhase {
    /// A multi-file transfer's card waiting for its source's turn (0 %).
    Pending,
    Running,
    Done,
    Cancelled,
    Failed(String),
}

/// The card's logo: what kind of work this card is, at a glance.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardLogo {
    FileCopy,
    DirCopy,
    FileMove,
    DirMove,
    Archive,
    Delete,
    Convert,
}

pub struct OpState {
    id: u64,
    title: String,
    total: u32,
    done: u32,
    current: Option<String>,
    phase: OpPhase,
    /// The logo a transfer card wears; `None` keeps the phase glyph.
    logo: Option<CardLogo>,
    cancel: Arc<AtomicBool>,
    /// Our copy engine waits while set (the shell engine ignores it).
    paused: Arc<AtomicBool>,
    started: Instant,
    /// The moment this card reached its final phase (None while it runs): its run lasted
    /// `ended_at - started`, which a finished card shows ("Completed in 200 ms").
    ended_at: Option<Instant>,
    /// The top-level source this card follows, when a transfer shows one card per source;
    /// `None`: the whole operation is this one card.
    src: Option<std::path::PathBuf>,
    /// A move's card (the "Move Pending" wording).
    moving: bool,
    /// The source's last tick settled every item of it, and whether they all made it.
    ended: bool,
    ended_ok: bool,
    /// (when, work done) pairs for the speed graph, newest last, bounded by time.
    samples: std::collections::VecDeque<Sample>,
    /// What the samples count, once the first one lands.
    unit: Option<WorkUnit>,
    /// The work planned for the whole card (0 = not known), in `unit`.
    work_total: u64,
    /// The last work value seen, to keep the samples monotonic.
    last_work: f64,
    /// The smoothed current speed (see [`speed_chart::ema_step`]).
    ema: Option<f64>,
    /// The details (speed graph) are open under this card.
    expanded: bool,
}

pub struct Ops {
    ops: Vec<OpState>,
    next: u64,
    pub open: bool,
    /// A failure the user has not looked at yet (the button turns red until opened).
    unseen_failure: bool,
    /// The window whose button opened the flyout (it is anchored there).
    owner: Option<AnyWindowHandle>,
    /// The flyout is drawn inside the window (it follows `open`, see `sync_popup`).
    in_window: bool,
    /// When the click-away layer closed the flyout: gpui records a press on every hovered
    /// hitbox, so the button sees the same click's other half on release — its toggle would
    /// flip the flyout straight back open. A click on the button within 350 ms of such a close
    /// is that half, and is swallowed.
    auto_closed: Option<Instant>,
    /// The list's scroll position, so the overlay scrollbar can follow it.
    scroll: ScrollHandle,
}

/// Finished operations kept in the list (Files keeps them until "Clear").
const HISTORY: usize = 30;

pub struct OpsGlobal(pub Entity<Ops>);
impl Global for OpsGlobal {}

impl OpState {
    /// One work tick (bytes or items) for the speed graph: a sample lands, the smoothed speed
    /// steps, and anything older than the graph's window leaves the buffer.
    fn push_work(&mut self, now: Instant, work: f64, unit: WorkUnit, total: u64) {
        if work < self.last_work {
            // a counter that went backwards (a new archive's bytes): not a speed sample
            return;
        }
        if self.unit.is_none() {
            self.unit = Some(unit);
        } else if self.unit != Some(unit) {
            return;
        }
        if total > 0 {
            self.work_total = total;
        }
        let prev = self.samples.back();
        let rate = match prev {
            Some(p) => {
                let dt = now.saturating_duration_since(p.t).as_secs_f64();
                if dt <= 0.0 {
                    f64::NAN
                } else {
                    (work - p.work) / dt
                }
            }
            None => 0.0,
        };
        if rate.is_finite() {
            self.ema = Some(speed_chart::ema_step(self.ema, rate));
        }
        self.samples.push_back(Sample::new(now, work));
        self.last_work = work;
        // TEMP (speed-graph debug): the samples and the smoothed speed, every 25th push
        if self.samples.len() % 25 == 1 {
            crate::dbg_log(&format!("push work={work} total={total} ema={:?}", self.ema));
        }
        while self.samples.front().is_some_and(|s| now.saturating_duration_since(s.t).as_secs_f64() > speed_chart::KEEP) {
            self.samples.pop_front();
        }
        while self.samples.len() > speed_chart::MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    /// A top-level source's byte tick, for the one-card-per-file view.
    fn push_source(&mut self, now: Instant, tick: &rf_linux::fileops::SourceTick) {
        self.push_work(now, tick.done as f64, WorkUnit::Byte, tick.total);
    }
}

enum Ev {
    Progress(u32, u32, Option<String>),
    /// One top-level source's tick (the per-file cards).
    Source(rf_linux::fileops::SourceTick),
    /// Work in real units (bytes or items), for the speed graph.
    Work(u64, u64, WorkUnit),
    /// The copy thread asks about names that already exist and waits for the reply.
    Ask(Vec<rf_linux::fastcopy::Conflict>, crate::conflict_dialog::Reply),
    Done(Result<bool, String>),
}

impl Ops {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self { ops: Vec::new(), next: 1, open: false, unseen_failure: false, owner: None, in_window: false, auto_closed: None, scroll: ScrollHandle::new() }
    }

    pub fn toggle(&mut self, owner: AnyWindowHandle, cx: &mut Context<Self>) {
        if !self.open && self.auto_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
            // this click is what closed it (the click-away layer took its half on the press)
            self.auto_closed = None;
            return;
        }
        self.owner = Some(owner);
        self.open = !self.open;
        if self.open {
            self.unseen_failure = false;
            self.auto_closed = None;
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            // the button's hitbox recorded this same click's press: its toggle on release must
            // not flip the flyout back open (see `auto_closed`)
            self.auto_closed = Some(Instant::now());
            cx.notify();
        }
    }

    fn clear_finished(&mut self, cx: &mut Context<Self>) {
        self.ops.retain(|o| matches!(o.phase, OpPhase::Running | OpPhase::Pending));
        self.unseen_failure = false;
        cx.notify();
    }

    /// Title, outcome and duration of an operation (for the "finished" notification).
    pub fn summary(&self, id: u64) -> Option<(String, OpPhase, Duration)> {
        self.ops.iter().find(|o| o.id == id).map(|o| (o.title.clone(), o.phase.clone(), o.started.elapsed()))
    }

    pub fn running(&self) -> usize {
        self.ops.iter().filter(|o| matches!(o.phase, OpPhase::Running | OpPhase::Pending)).count()
    }

    /// True when every running operation is paused: the button's loader stands still then.
    fn all_paused(&self) -> bool {
        let run: Vec<&OpState> = self.ops.iter().filter(|o| matches!(o.phase, OpPhase::Running | OpPhase::Pending)).collect();
        !run.is_empty() && run.iter().all(|o| o.paused.load(Ordering::Relaxed))
    }

    /// What the taskbar buttons show: the running operations' progress, yellow when all are
    /// paused, red while a failure is unseen.
    fn taskbar(&self) -> rf_linux::taskbar_progress::State {
        use rf_linux::taskbar_progress::State;
        let run: Vec<&OpState> = self.ops.iter().filter(|o| matches!(o.phase, OpPhase::Running | OpPhase::Pending)).collect();
        let Some(v) = self.overall() else { return State::None };
        if run.iter().all(|o| o.total == 0) {
            State::Busy
        } else if self.unseen_failure {
            State::Error(v)
        } else if run.iter().all(|o| o.paused.load(Ordering::Relaxed)) {
            State::Paused(v)
        } else {
            State::Normal(v)
        }
    }

    fn overall(&self) -> Option<f32> {
        let run: Vec<&OpState> = self.ops.iter().filter(|o| matches!(o.phase, OpPhase::Running | OpPhase::Pending)).collect();
        if run.is_empty() {
            return None;
        }
        // pending cards and ones whose total is not known yet have no share to average in
        let known: Vec<f32> = run.iter().filter(|o| o.total > 0).map(|o| o.done as f32 / o.total as f32).collect();
        if known.is_empty() {
            return Some(0.0);
        }
        Some(known.iter().sum::<f32>() / known.len() as f32)
    }
}

/// Starts a tracked operation. `work` runs on a new thread with COM initialized.
pub fn start(
    cx: &mut App,
    title: String,
    work: impl FnOnce(Arc<Tracker>) -> anyhow::Result<bool> + Send + 'static,
) {
    start_with(cx, title, work, None)
}

/// Called on the UI thread when the operation ends; `true` = it succeeded.
pub type OnDone = Box<dyn FnOnce(bool, &mut App)>;

/// The conflict questions' channel: the worker blocks on it, the UI shows the dialog and sends
/// the answers back. No reply (the dialog went away) or a cancel meanwhile = cancel.
#[allow(clippy::type_complexity)]
fn ask_hook(tx: mpsc::UnboundedSender<Ev>, asking_cancel: Arc<AtomicBool>) -> Box<dyn Fn(&[rf_linux::fastcopy::Conflict]) -> Option<Vec<rf_linux::fastcopy::Resolve>> + Send + Sync> {
    Box::new(move |list| {
        let (rtx, rrx) = std::sync::mpsc::channel();
        tx.unbounded_send(Ev::Ask(list.to_vec(), rtx)).ok()?;
        loop {
            match rrx.recv_timeout(Duration::from_millis(200)) {
                Ok(answer) => return answer,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !asking_cancel.load(Ordering::Relaxed) => {}
                Err(_) => return None,
            }
        }
    })
}

/// Like [`start`], with a callback when the work is over (e.g. refresh a view after `git pull`).
pub fn start_with(
    cx: &mut App,
    title: String,
    work: impl FnOnce(Arc<Tracker>) -> anyhow::Result<bool> + Send + 'static,
    on_done: Option<OnDone>,
) {
    start_with_logo(cx, title, work, on_done, None)
}

/// Like [`start`], but the card wears the given logo.
pub fn start_logo(cx: &mut App, title: String, logo: CardLogo, work: impl FnOnce(Arc<Tracker>) -> anyhow::Result<bool> + Send + 'static) {
    start_with_logo(cx, title, work, None, Some(logo))
}

/// Like [`start_with`], but the card wears the logo of its kind of work.
pub fn start_with_logo(
    cx: &mut App,
    title: String,
    work: impl FnOnce(Arc<Tracker>) -> anyhow::Result<bool> + Send + 'static,
    on_done: Option<OnDone>,
    logo: Option<CardLogo>,
) {
    let Some(entity) = cx.try_global::<OpsGlobal>().map(|g| g.0.clone()) else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    // questions about the operation go to the window it was started from
    let origin = cx.active_window();
    let (tx, mut rx) = mpsc::unbounded::<Ev>();
    let id = entity.update(cx, |ops, cx| {
        let id = ops.next;
        ops.next += 1;
        ops.ops.push(OpState {
            id,
            title,
            total: 0,
            done: 0,
            current: None,
            phase: OpPhase::Running,
            cancel: cancel.clone(),
            paused: paused.clone(),
            started: Instant::now(),
            ended_at: None,
            src: None,
            moving: false,
            ended: false,
            ended_ok: false,
            samples: Default::default(),
            unit: None,
            work_total: 0,
            last_work: 0.0,
            ema: None,
            logo,
            expanded: false,
        });
        cx.notify();
        id
    });

    let ptx = tx.clone();
    let asking_cancel = cancel.clone();
    let last = std::sync::Mutex::new(Instant::now() - Duration::from_secs(1));
    let mut tracker = Tracker::new(
        Box::new(move |t, d, cur| {
            // ~20 updates/s max; item names always go through.
            let mut l = last.lock().unwrap();
            if cur.is_some() || l.elapsed() >= Duration::from_millis(50) || d >= t {
                *l = Instant::now();
                let _ = ptx.unbounded_send(Ev::Progress(t, d, cur));
            }
        }),
        cancel,
    );
    tracker.paused = paused;
    // the speed graph listens: per-source byte ticks and the whole's work in real units
    let stx = tx.clone();
    tracker.on_source = Some(Box::new(move |tick| {
        let _ = stx.unbounded_send(Ev::Source(tick));
    }));
    let wtx = tx.clone();
    tracker.on_work = Some(Box::new(move |done, total, unit| {
        let _ = wtx.unbounded_send(Ev::Work(done, total, unit));
    }));
    tracker.ask = Some(ask_hook(tx.clone(), asking_cancel));
    let tracker = Arc::new(tracker);
    std::thread::Builder::new()
        .name("rf-op".into())
        .spawn(move || {
            rf_linux::shell::ensure_com();
            let r = work(tracker).map_err(|e| format!("{e:#}"));
            let _ = tx.unbounded_send(Ev::Done(r));
        })
        .ok();

    cx.spawn(async move |cx| {
        let mut ended = false;
        let mut ok = false;
        while let Some(first) = rx.next().await {
            let mut evs = vec![first];
            while let Ok(e) = rx.try_recv() {
                evs.push(e);
            }
            let mut finished = false;
            let mut asks = Vec::new();
            let _ = entity.update(cx, |ops, cx| {
                if let Some(op) = ops.ops.iter_mut().find(|o| o.id == id) {
                    for e in evs {
                        match e {
                            Ev::Ask(list, reply) => {
                                op.current = Some(t!("Items with the same name exist at the destination").to_string());
                                asks.push((list, reply));
                            }
                            Ev::Progress(t, d, cur) => {
                                if t > 0 {
                                    op.total = t;
                                    op.done = d;
                                }
                                if cur.is_some() {
                                    op.current = cur;
                                }
                            }
                            // (a single card has no per-source ticks to follow: the byte ticks
                            // only feed its speed graph)
                            Ev::Source(tick) => {
                                let now = Instant::now();
                                op.push_source(now, &tick);
                            }
                            Ev::Work(done, total, unit) => {
                                let now = Instant::now();
                                op.push_work(now, done as f64, unit, total);
                            }
                            Ev::Done(r) => {
                                finished = true;
                                ok = matches!(r, Ok(true));
                                op.phase = match r {
                                    Ok(true) => OpPhase::Done,
                                    Ok(false) => OpPhase::Cancelled,
                                    Err(e) => OpPhase::Failed(e),
                                };
                                op.ended_at = Some(Instant::now());
                                op.done = op.total;
                            }
                        }
                    }
                }
                if finished {
                    if ops.ops.iter().any(|o| o.id == id && matches!(o.phase, OpPhase::Failed(_))) && !ops.open {
                        ops.unseen_failure = true;
                    }
                    // keep a bounded history of finished operations (oldest finished go first)
                    while ops.ops.len() > HISTORY {
                        let Some(ix) = ops.ops.iter().position(|o| !matches!(o.phase, OpPhase::Running | OpPhase::Pending)) else { break };
                        ops.ops.remove(ix);
                    }
                }
                cx.notify();
            });
            for (list, reply) in asks {
                let _ = cx.update(|cx| crate::conflict_dialog::show(list, reply, origin, cx));
            }
            if finished {
                ended = true;
                break;
            }
        }
        if !ended {
            // worker died without reporting (panic / spawn failure): don't spin forever
            let _ = entity.update(cx, |ops, cx| {
                if let Some(op) = ops.ops.iter_mut().find(|o| o.id == id) {
                    op.phase = OpPhase::Failed(t!("The operation ended unexpectedly").into());
                }
                ops.unseen_failure |= !ops.open;
                cx.notify();
            });
        }
        let _ = cx.update(|cx| crate::background::op_finished(&entity, id, cx));
        if let Some(done) = on_done {
            let _ = cx.update(|cx| done(ok, cx));
        }
    })
    .detach();
}

/// Starts a transfer that shows one Status Center card per top-level source: every card starts
/// Pending ("Copy Pending" / "Move Pending", 0 %) and follows its own source's ticks until the
/// operation ends. `cards` are (title, source) pairs; `notify` is the whole's word for the
/// "finished" notification.
fn start_group(
    cx: &mut App,
    notify: String,
    cards: Vec<(String, std::path::PathBuf)>,
    moving: bool,
    work: impl FnOnce(Arc<Tracker>) -> anyhow::Result<bool> + Send + 'static,
    on_done: Option<OnDone>,
) {
    let Some(entity) = cx.try_global::<OpsGlobal>().map(|g| g.0.clone()) else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    // every card pauses on its own: the engine waits only the paused source's items
    let mut src_pause: Vec<(std::path::PathBuf, Arc<AtomicBool>)> = Vec::new();
    // questions about the operation go to the window it was started from
    let origin = cx.active_window();
    let (tx, mut rx) = mpsc::unbounded::<Ev>();
    let ids: Vec<u64> = entity.update(cx, |ops, cx| {
        let mut ids = Vec::new();
        for (title, src) in cards {
            let paused = Arc::new(AtomicBool::new(false));
            src_pause.push((src.clone(), paused.clone()));
            let is_dir = src.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false);
            let id = ops.next;
            ops.next += 1;
            ids.push(id);
            ops.ops.push(OpState {
                id,
                title,
                total: 0,
                done: 0,
                current: None,
                phase: OpPhase::Pending,
                cancel: cancel.clone(),
                paused,
                started: Instant::now(),
                ended_at: None,
                src: Some(src),
                moving,
                ended: false,
                ended_ok: false,
                samples: Default::default(),
                unit: None,
                work_total: 0,
                last_work: 0.0,
                ema: None,
                logo: Some(logo_for(moving, is_dir)),
                expanded: false,
            });
        }
        cx.notify();
        ids
    });

    let ptx = tx.clone();
    let stx = tx.clone();
    let asking_cancel = cancel.clone();
    let last = std::sync::Mutex::new(Instant::now() - Duration::from_secs(1));
    let mut tracker = Tracker::new(
        Box::new(move |t, d, cur| {
            // the cards follow their sources' own ticks; the aggregate only throttles here
            let mut l = last.lock().unwrap();
            if cur.is_some() || l.elapsed() >= Duration::from_millis(50) || d >= t {
                *l = Instant::now();
                let _ = ptx.unbounded_send(Ev::Progress(t, d, cur));
            }
        }),
        cancel,
    );
    tracker.src_pause = src_pause;
    tracker.on_source = Some(Box::new(move |tick| {
        let _ = stx.unbounded_send(Ev::Source(tick));
    }));
    tracker.ask = Some(ask_hook(tx.clone(), asking_cancel));
    let tracker = Arc::new(tracker);
    std::thread::Builder::new()
        .name("rf-op".into())
        .spawn(move || {
            rf_linux::shell::ensure_com();
            let r = work(tracker).map_err(|e| format!("{e:#}"));
            let _ = tx.unbounded_send(Ev::Done(r));
        })
        .ok();

    cx.spawn(async move |cx| {
        let mut ended = false;
        let mut ok = false;
        let mut final_phase = OpPhase::Cancelled;
        while let Some(first) = rx.next().await {
            let mut evs = vec![first];
            while let Ok(e) = rx.try_recv() {
                evs.push(e);
            }
            let mut finished = false;
            let mut asks = Vec::new();
            let _ = entity.update(cx, |ops, cx| {
                for e in evs {
                    match e {
                        Ev::Ask(list, reply) => asks.push((list, reply)),
                        // the aggregate means nothing per card: each follows its own source
                        Ev::Progress(_, _, _) => {}
                        // (each card follows its own source's ticks; the whole's word adds nothing)
                        Ev::Work(_, _, _) => {}
                        Ev::Source(tick) => {
                            // (this group's cards only: another transfer of the same folder has
                            // its own channel — but its cards live in the same list)
                            if let Some(op) = ops.ops.iter_mut().filter(|o| ids.contains(&o.id)).find(|o| o.src.as_deref() == Some(tick.src.as_path())) {
                                op.push_source(Instant::now(), &tick);
                                if tick.total > 0 {
                                    op.total = 1000;
                                    op.done = (tick.done.min(tick.total) as u128 * 1000 / tick.total as u128) as u32;
                                }
                                if tick.current.is_some() || op.done > 0 {
                                    op.phase = OpPhase::Running;
                                }
                                if let Some(c) = tick.current {
                                    op.current = Some(c);
                                }
                                if tick.ended {
                                    op.ended = true;
                                    op.ended_ok = tick.ok;
                                    // the card's own finish, kept over the whole operation's one
                                    op.ended_at = Some(Instant::now());
                                    op.done = op.total;
                                }
                            }
                        }
                        Ev::Done(r) => {
                            finished = true;
                            ok = matches!(r, Ok(true));
                            for op in ops.ops.iter_mut().filter(|o| ids.contains(&o.id)) {
                                op.phase = match &r {
                                    Ok(true) => OpPhase::Done,
                                    Ok(false) => {
                                        if op.ended {
                                            OpPhase::Done
                                        } else {
                                            OpPhase::Cancelled
                                        }
                                    }
                                    Err(e) => {
                                        if op.ended && op.ended_ok {
                                            OpPhase::Done
                                        } else {
                                            OpPhase::Failed(e.clone())
                                        }
                                    }
                                };
                                // a card its source never settled on: the whole's end is its end
                                op.ended_at.get_or_insert_with(Instant::now);
                                if matches!(op.phase, OpPhase::Done) {
                                    op.done = op.total;
                                    op.current = None;
                                }
                            }
                            // the notification's word for the whole: the result itself
                            final_phase = match &r {
                                Ok(true) => OpPhase::Done,
                                Ok(false) => {
                                    if ops.ops.iter().filter(|o| ids.contains(&o.id)).all(|o| o.ended) {
                                        OpPhase::Done
                                    } else {
                                        OpPhase::Cancelled
                                    }
                                }
                                Err(e) => OpPhase::Failed(e.clone()),
                            };
                            if matches!(r, Err(_)) && !ops.open {
                                ops.unseen_failure = true;
                            }
                            // keep a bounded history of finished cards (oldest finished go first)
                            while ops.ops.len() > HISTORY {
                                let Some(ix) = ops.ops.iter().position(|o| !matches!(o.phase, OpPhase::Running | OpPhase::Pending)) else { break };
                                ops.ops.remove(ix);
                            }
                        }
                    }
                }
                cx.notify();
            });
            for (list, reply) in asks {
                let _ = cx.update(|cx| crate::conflict_dialog::show(list, reply, origin, cx));
            }
            if finished {
                ended = true;
                break;
            }
        }
        if !ended {
            // worker died without reporting (panic / spawn failure): don't spin forever
            let _ = entity.update(cx, |ops, cx| {
                for op in ops.ops.iter_mut().filter(|o| ids.contains(&o.id)) {
                    if matches!(op.phase, OpPhase::Running | OpPhase::Pending) {
                        op.phase = OpPhase::Failed(t!("The operation ended unexpectedly").into());
                    }
                }
                ops.unseen_failure |= !ops.open;
                cx.notify();
            });
            final_phase = OpPhase::Failed(t!("The operation ended unexpectedly").into());
        }
        let took = entity.update(cx, |ops, _| ops.ops.iter().filter(|o| ids.contains(&o.id)).map(|o| o.started.elapsed()).max().unwrap_or_default());
        let _ = cx.update(|cx| crate::background::notify_finish(notify, final_phase, took, cx));
        if let Some(done) = on_done {
            let _ = cx.update(|cx| done(ok, cx));
        }
    })
    .detach();
}

fn short(p: &Path) -> String {
    rf_core::history::display_name(p)
}

/// Copy/move with progress in the Status Center.
pub fn transfer(cx: &mut App, kind: Transfer, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf) {
    transfer_ex(cx, kind, sources, dest, true)
}

/// Like [`transfer`], then `after` on the UI thread with the items that arrived at the top of
/// `dest` (new copies, merged folders), e.g. to select them.
pub fn transfer_then(cx: &mut App, kind: Transfer, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf, after: impl FnOnce(Vec<std::path::PathBuf>, &mut App) + 'static) {
    transfer_inner(cx, kind, sources, dest, true, Some(Box::new(after)));
}

/// `record = false` for undo/redo replays (they must not land on the undo stack again).
pub fn transfer_ex(cx: &mut App, kind: Transfer, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf, record: bool) {
    transfer_inner(cx, kind, sources, dest, record, None);
}

#[allow(clippy::type_complexity)]
fn transfer_inner(
    cx: &mut App,
    kind: Transfer,
    sources: Vec<std::path::PathBuf>,
    dest: std::path::PathBuf,
    record: bool,
    after: Option<Box<dyn FnOnce(Vec<std::path::PathBuf>, &mut App)>>,
) {
    // into a folder inside an archive: add to the archive (copy semantics; RAR/ISO refuse)
    if let Some((archive, inner)) = crate::archive_view::split(&dest) {
        crate::archive_view::add_into(cx, archive, inner, sources);
        return;
    }
    let verb = match kind {
        Transfer::Copy => t!("Copying"),
        Transfer::Move => t!("Moving"),
    };
    let title = format!("{verb}: {} → {}", crate::i18n::items(sources.len()), short(&dest));
    let s = cx.global::<crate::settings::Settings>();
    let (fast, verify, limit) = (s.fast_file_ops, s.copy_verify.engine(), u64::from(s.copy_speed_limit) << 20);
    let arrived = Arc::new(std::sync::Mutex::new(Vec::<std::path::PathBuf>::new()));
    let landed = arrived.clone();
    let top = dest.clone();
    // a tag follows its item to where a move takes it (it followed a rename only): what is tagged is looked up here,
    // before the move; where each went is read from the engine's pairs on the worker, and the tags move when it is done
    let tagged = if kind == Transfer::Move { crate::tags::under(cx, &sources) } else { Vec::new() };
    let tag_moves = Arc::new(std::sync::Mutex::new(Vec::<(std::path::PathBuf, std::path::PathBuf)>::new()));
    let tags_went = tag_moves.clone();
    let on_done: Option<OnDone> = Some(Box::new(move |_, cx: &mut App| {
        crate::tags::follow(cx, &std::mem::take(&mut *tag_moves.lock().unwrap()));
        if let Some(f) = after {
            f(std::mem::take(&mut *arrived.lock().unwrap()), cx);
        }
    }));
    let cards: Vec<(String, std::path::PathBuf)> = if sources.len() > 1 { sources.iter().map(|s| (short(s), s.clone())).collect() } else { Vec::new() };
    // a single source's card wears the logo of its kind (before `work` takes the sources)
    let one_logo = sources
        .first()
        .map(|s| std::fs::symlink_metadata(s).map(|m| m.is_dir()).unwrap_or(false))
        .map(|dir| logo_for(kind == Transfer::Move, dir));
    let work = move |t: Arc<Tracker>| {
        t.set_verify(verify);
        t.limit.store(limit, Ordering::Relaxed);
        // the scan before the first byte walks the whole batch: say so, instead of leaving a
        // silent elapsed timer while a big tree is being looked at (Explorer's word for it)
        (t.on_progress)(0, 0, Some(t!("Calculating").to_string()));
        // our engine (conflicts asked in one list); Windows' engine when it is turned off
        let r = if fast {
            rf_linux::fastcopy::transfer(kind, &sources, &dest, t.clone())
        } else {
            fileops::transfer_tracked(kind, &sources, &dest, t.clone())
        };
        let pairs = t.results.lock().unwrap().clone();
        *tags_went.lock().unwrap() = rf_core::tags::moved_to(&tagged, &pairs);
        // what now sits directly in the destination: the new item, or the folder a merge went into
        let mut tops: Vec<std::path::PathBuf> = Vec::new();
        for (_, dst) in &pairs {
            if let Some(first) = dst.strip_prefix(&top).ok().and_then(|rel| rel.components().next()) {
                let p = top.join(first);
                if !tops.contains(&p) {
                    tops.push(p);
                }
            }
        }
        *landed.lock().unwrap() = tops;
        if record && !pairs.is_empty() {
            crate::undo::push(crate::undo::UndoOp::Transferred { kind, pairs });
        }
        r
    };
    if cards.is_empty() {
        start_with_logo(cx, title, work, on_done, one_logo);
    } else {
        // one card per file: each follows its own progress, and the ones that have not started
        // yet wait as "Copy Pending" / "Move Pending" at 0 %
        start_group(cx, title.clone(), cards, kind == Transfer::Move, work, on_done);
    }
}

/// A copy or move cut off by a crash or a shutdown: asked about once the main window is up
/// (Resume / Discard / Later), one job at a time.
pub fn offer_resume(cx: &mut App) {
    let found = cx.background_spawn(async {
        // let the window settle first; the scan itself is a directory listing
        std::thread::sleep(std::time::Duration::from_millis(700));
        rf_linux::fastcopy::interrupted()
    });
    cx.spawn(async move |cx| {
        let list = found.await;
        let Some(job) = list.into_iter().next() else { return };
        cx.update(|cx| {
            let Some(w) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
            let _ = w.update(cx, |_, window, cx| ask_resume(job, window, cx));
        });
    })
    .detach();
}

fn ask_resume(job: rf_linux::fastcopy::Interrupted, window: &mut gpui_kit::Window, cx: &mut App) {
    use crate::prompt::{Button, Kind};
    let title = match job.kind {
        Transfer::Copy => t!("A copy was cut off"),
        Transfer::Move => t!("A move was cut off"),
    };
    let what = format!("{} → {}", crate::i18n::items(job.sources.len()), short(&job.dest));
    let msg = format!(
        "{what}\n{} / {} {}\n\n{}",
        job.done.min(job.files),
        job.files,
        t!("files done"),
        t!("Carry on where it stopped? Files already done are checked against their sources again; partly copied ones are copied again.")
    );
    let (j1, j2) = (job.clone(), job.clone());
    crate::prompt::show(
        title,
        Some(msg),
        None,
        vec![
            Button::new(t!("Resume"), Kind::Primary, move |_, _, cx| {
                resume_job(cx, j1.clone());
                offer_resume(cx);
                Ok(())
            }),
            Button::new(t!("Discard"), Kind::Normal, move |_, _, cx| {
                // what was copied stays where it is
                rf_linux::fastcopy::discard(&j2.journal);
                offer_resume(cx);
                Ok(())
            }),
            Button::new(t!("Later"), Kind::Normal, |_, _, _| Ok(())),
        ],
        window,
        cx,
    );
}

/// Carries a cut-off job on in the Status Center, with its original plan.
pub fn resume_job(cx: &mut App, job: rf_linux::fastcopy::Interrupted) {
    let verb = match job.kind {
        Transfer::Copy => t!("Copying"),
        Transfer::Move => t!("Moving"),
    };
    let title = format!("{verb}: {} → {}", crate::i18n::items(job.sources.len()), short(&job.dest));
    let limit = u64::from(cx.global::<crate::settings::Settings>().copy_speed_limit) << 20;
    start(cx, title, move |t| {
        t.limit.store(limit, Ordering::Relaxed);
        rf_linux::fastcopy::resume(&job.journal, t)
    });
}

pub fn archive_progress_pub(t: &Tracker) -> impl FnMut(rf_archive::Progress) + '_ {
    archive_progress(t)
}

/// Archive progress (bytes) → tracker units (permille, fits u32).
fn archive_progress(t: &Tracker) -> impl FnMut(rf_archive::Progress) + '_ {
    move |p: rf_archive::Progress| {
        let total = p.total_bytes.max(1);
        let done = (p.done_bytes.min(total) * 1000 / total) as u32;
        t.report_work(p.done_bytes.min(total), total, WorkUnit::Byte);
        (t.on_progress)(1000, done, Some(p.current))
    }
}

/// Where an archive from the file list is extracted.
#[derive(Debug, Clone, PartialEq)]
pub enum ExtractTo {
    /// Its own folder, as is.
    Here,
    /// A new folder named after it, next to it.
    Named,
    /// Its own folder when everything in it is under one folder (or it is a single file),
    /// otherwise a new folder named after it.
    Smart,
    /// This folder, as is.
    Into(std::path::PathBuf),
    /// "Smart", inside this folder (several archives extracted to a chosen folder).
    SmartInto(std::path::PathBuf),
}

/// Extracts each archive as its own job. Protected ones ask for their password one after the
/// other (probed off the UI thread); the others start at once.
pub fn extract_to(cx: &mut App, archives: Vec<std::path::PathBuf>, to: ExtractTo) {
    let probe = cx.background_spawn({
        let list = archives.clone();
        async move { list.iter().map(|a| crate::archive_view::needs_password_now(a)).collect::<Vec<bool>>() }
    });
    cx.spawn(async move |cx| {
        let need = probe.await;
        cx.update(|cx| {
            let mut ask = Vec::new();
            for (a, need) in archives.into_iter().zip(need) {
                if need { ask.push(a) } else { extract_now(cx, a, to.clone()) }
            }
            ask.reverse();
            ask_then_extract(cx, ask, to);
        });
    })
    .detach();
}

/// Asks for a folder (the desktop's folder dialog) and extracts the archives there: one
/// archive as is, several each the "smart" way (its own folder, unless it already is one).
/// Asks for a folder (the desktop's folder chooser) and copies the items there: F5 of Total Commander's keys in a tab with one
/// pane.
pub fn copy_pick(cx: &mut App, sources: Vec<std::path::PathBuf>) {
    let (tx, rx) = futures::channel::oneshot::channel::<Option<std::path::PathBuf>>();
    let title = t!("Copy to a folder").to_string();
    rf_linux::sta::run(move |owner| {
        let _ = tx.send(rf_linux::dialogs::pick(owner, &title, rf_linux::dialogs::Pick::Folder));
    });
    cx.spawn(async move |cx| {
        let Ok(Some(dest)) = rx.await else { return };
        cx.update(|cx| transfer(cx, Transfer::Copy, sources, dest));
    })
    .detach();
}

/// Asks for a folder (the desktop's folder chooser) and moves the items there.
pub fn move_pick(cx: &mut App, sources: Vec<std::path::PathBuf>) {
    let (tx, rx) = futures::channel::oneshot::channel::<Option<std::path::PathBuf>>();
    let title = t!("Move to a folder").to_string();
    rf_linux::sta::run(move |owner| {
        let _ = tx.send(rf_linux::dialogs::pick(owner, &title, rf_linux::dialogs::Pick::Folder));
    });
    cx.spawn(async move |cx| {
        let Ok(Some(dest)) = rx.await else { return };
        cx.update(|cx| transfer(cx, Transfer::Move, sources, dest));
    })
    .detach();
}

pub fn extract_pick(cx: &mut App, archives: Vec<std::path::PathBuf>) {
    if archives.is_empty() {
        return;
    }
    let (tx, rx) = futures::channel::oneshot::channel::<Option<std::path::PathBuf>>();
    let title = t!("Folder to extract to").to_string();
    rf_linux::sta::run(move |owner| {
        let _ = tx.send(rf_linux::dialogs::pick(owner, &title, rf_linux::dialogs::Pick::Folder));
    });
    cx.spawn(async move |cx| {
        let Ok(Some(dir)) = rx.await else { return };
        cx.update(|cx| {
            let to = if archives.len() == 1 { ExtractTo::Into(dir) } else { ExtractTo::SmartInto(dir) };
            extract_to(cx, archives, to);
        });
    })
    .detach();
}

/// Asks for the password of the last archive of `rest`, starts it, and goes on with the others.
fn ask_then_extract(cx: &mut App, mut rest: Vec<std::path::PathBuf>, to: ExtractTo) {
    let Some(archive) = rest.pop() else { return };
    if let Some(w) = cx.active_window() {
        let (a, t, r) = (archive.clone(), to.clone(), rest.clone());
        let asked = w
            .update(cx, |_, window, cx| {
                crate::archive_view::ask_password(archive.clone(), false, window, cx, move |cx| {
                    extract_now(cx, a.clone(), t.clone());
                    // (the prompt is still closing: the next one opens after it)
                    let (r, t) = (r.clone(), t.clone());
                    cx.defer(move |cx| ask_then_extract(cx, r, t));
                })
            })
            .is_ok();
        if asked {
            return;
        }
    }
    extract_now(cx, archive, to.clone());
    ask_then_extract(cx, rest, to);
}

fn extract_now(cx: &mut App, archive: std::path::PathBuf, to: ExtractTo) {
    let title = match &to {
        ExtractTo::Into(d) | ExtractTo::SmartInto(d) => format!("{} {} → {}", t!("Extracting:"), short(&archive), short(d)),
        _ => format!("{} {}", t!("Extracting:"), short(&archive)),
    };
    // the folder holding the result, when it is a new one: opened afterwards if the user wants
    let made = Arc::new(parking_lot::Mutex::new(None::<std::path::PathBuf>));
    let made2 = made.clone();
    let work = move |t: Arc<Tracker>| {
        let opts = crate::archive_view::options(&archive);
        let parent = archive.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let smart = |into: &std::path::Path| match rf_archive::list_with(&archive, &opts) {
            Ok(entries) => {
                let (d, r) = rf_archive::smart_dest(&archive, into, &entries);
                let r = (r != parent).then_some(r);
                (d, r)
            }
            // (a wrong password and the like: the extraction below reports it)
            Err(_) => {
                let d = rf_archive::named_dir(&archive, into);
                (d.clone(), Some(d))
            }
        };
        let (dest, result) = match &to {
            ExtractTo::Here => (parent.clone(), None),
            ExtractTo::Named => {
                let d = rf_archive::smart_extract_dir(&archive);
                (d.clone(), Some(d))
            }
            ExtractTo::Into(d) => (d.clone(), Some(d.clone())),
            ExtractTo::Smart => smart(&parent),
            ExtractTo::SmartInto(d) => smart(d),
        };
        let cancel = t.cancel.clone();
        let mut prog = archive_progress(&t);
        match rf_archive::extract_with(&archive, &dest, &opts, &mut prog, &|| cancel.load(Ordering::Relaxed)) {
            Ok(_) => {
                *made2.lock() = result;
                Ok(true)
            }
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => {
                if crate::archive_view::password_problem(&e) == Some(true) {
                    // forget it: the next attempt asks again
                    crate::archive_view::set_password(&archive, None);
                }
                Err(e)
            }
        }
    };
    let done: OnDone = Box::new(move |ok, cx| {
        let dir = made.lock().take();
        if let (true, Some(dir), true) = (ok, dir, cx.global::<crate::settings::Settings>().open_after_extract)
            && dir.is_dir()
        {
            crate::workspace::route_ipc(dir.to_string_lossy().into_owned(), cx);
        }
    });
    start_with_logo(cx, title, work, Some(done), Some(CardLogo::Archive));
}

/// Creates an archive with options: a password, a 7z dictionary size, parts of a given size.
pub fn compress_opts(cx: &mut App, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf, format: rf_archive::Format, level: u32, opts: rf_archive::CompressOptions) {
    let title = format!("{} {} → {}", t!("Compressing:"), crate::i18n::items(sources.len()), short(&dest));
    start_logo(cx, title, CardLogo::Archive, move |t| {
        let cancel = t.cancel.clone();
        let mut prog = archive_progress(&t);
        match rf_archive::compress_with(&sources, &dest, format, level, &opts, &mut prog, &|| cancel.load(Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

/// RAR through WinRAR's Rar.exe (`level` 0…9).
pub fn compress_rar(cx: &mut App, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf, level: u32, password: Option<String>) {
    let title = format!("{} {} → {}", t!("Compressing:"), crate::i18n::items(sources.len()), short(&dest));
    start_logo(cx, title, CardLogo::Archive, move |t| {
        let cancel = t.cancel.clone();
        let mut prog = archive_progress(&t);
        match rf_archive::compress_rar(&sources, &dest, level, password.as_deref(), &mut prog, &|| cancel.load(Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

pub fn compress(cx: &mut App, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf, format: rf_archive::Format) {
    compress_level(cx, sources, dest, format, 5)
}

/// `level`: 0 store … 9 smallest.
pub fn compress_level(cx: &mut App, sources: Vec<std::path::PathBuf>, dest: std::path::PathBuf, format: rf_archive::Format, level: u32) {
    let title = format!("{} {} → {}", t!("Compressing:"), crate::i18n::items(sources.len()), short(&dest));
    start_logo(cx, title, CardLogo::Archive, move |t| {
        let cancel = t.cancel.clone();
        let mut prog = archive_progress(&t);
        match rf_archive::compress(&sources, &dest, format, level, &mut prog, &|| cancel.load(Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

/// Archives into another archive format, each beside itself (`rf_archive::convert`). One after another in one Status Center entry;
/// the files that could not be converted are said at the end.
pub fn convert_archives(cx: &mut App, sources: Vec<std::path::PathBuf>, format: rf_archive::Format) {
    let title = format!("{} {} → {}", t!("Converting:"), crate::i18n::items(sources.len()), format.extension());
    start_logo(cx, title, CardLogo::Convert, move |t| {
        let cancel = t.cancel.clone();
        let mut failed: Vec<(String, String)> = Vec::new();
        let n = sources.len() as u64;
        // (bytes of the archives finished, bytes of the one in work: the speed graph's counter
        // walks the whole run, not one archive)
        let mut cum = (0u64, 0u64);
        for (i, source) in sources.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let i = i as u64;
            // (each archive is its share of the bar)
            let mut prog = |p: rf_archive::Progress| {
                let total = p.total_bytes.max(1);
                let done = ((i * 1000 + p.done_bytes.min(total) * 1000 / total) / n.max(1)) as u32;
                if p.total_bytes != cum.1 {
                    cum.0 += cum.1;
                    cum.1 = p.total_bytes;
                }
                t.report_work(cum.0 + p.done_bytes.min(cum.1), cum.0 + cum.1, WorkUnit::Byte);
                (t.on_progress)(1000, done, Some(p.current));
            };
            match rf_archive::convert(source, format, 5, &mut prog, &|| cancel.load(Ordering::Relaxed)) {
                Ok(_) => {}
                Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => return Ok(false),
                Err(e) => {
                    log::warn!("convert to {}: {}: {e:#}", format.extension(), source.display());
                    failed.push((rf_core::history::display_name(source), format!("{e:#}")));
                }
            }
        }
        match failed.first() {
            Some((name, why)) => anyhow::bail!(
                "{}",
                t!("{n} file(s) could not be converted. The first: {name}: {why}").replace("{n}", &failed.len().to_string()).replace("{name}", name).replace("{why}", why)
            ),
            None => Ok(true),
        }
    });
}

/// The files of `outcomes` that failed, named, with why (and logged).
fn failures(outcomes: &[rf_linux::convert::Outcome], to: &str) -> Vec<(String, String)> {
    outcomes
        .iter()
        .filter_map(|o| {
            let e = o.result.as_ref().err()?;
            log::warn!("convert to {to}: {}: {e:#}", o.source.display());
            Some((rf_core::history::display_name(&o.source), format!("{e:#}")))
        })
        .collect()
}

/// Pictures written in another format next to their originals (the converter). Nothing is replaced: a name that is taken gets a
/// number. The files run a few at a time; one that cannot be read is named when the work ends, and the others are still made.
pub fn convert_pictures(cx: &mut App, sources: Vec<std::path::PathBuf>, format: rf_convert::PictureFormat, options: rf_convert::PictureOptions) {
    let title = format!("{} {} → {}", t!("Converting:"), crate::convert_documents::named(&sources), format.label());
    start_logo(cx, title, CardLogo::Convert, move |t| {
        let progress = |done: u32, total: u32, name: &str| {
            (t.on_progress)(total, done, Some(name.to_string()));
            t.report_work(done as u64, total as u64, WorkUnit::Item);
        };
        let outcomes = rf_linux::convert::pictures(&sources, format, &options, &t.cancel, &progress);
        match crate::convert_documents::failed_message(&failures(&outcomes, format.label())) {
            Some(m) => anyhow::bail!("{m}"),
            // (stopped before every file was begun: cancelled, not done)
            None => Ok(outcomes.len() == sources.len()),
        }
    });
}

/// Text files (plain text, Markdown, HTML) into one another, each beside itself.
pub fn convert_texts(cx: &mut App, sources: Vec<std::path::PathBuf>, format: rf_convert::TextFormat) {
    let title = format!("{} {} → {}", t!("Converting:"), crate::convert_documents::named(&sources), format.label());
    start_logo(cx, title, CardLogo::Convert, move |t| {
        let mut failed: Vec<(String, String)> = Vec::new();
        let n = sources.len() as u32;
        for (i, source) in sources.iter().enumerate() {
            if t.cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            (t.on_progress)(n, i as u32, Some(rf_core::history::display_name(source)));
            t.report_work(i as u64, n as u64, WorkUnit::Item);
            if let Err(e) = rf_convert::convert_text_file(source, format) {
                log::warn!("convert to {}: {}: {e:#}", format.label(), source.display());
                failed.push((rf_core::history::display_name(source), format!("{e:#}")));
            }
        }
        match crate::convert_documents::failed_message(&failed) {
            Some(m) => anyhow::bail!("{m}"),
            None => Ok(true),
        }
    });
}

/// Audio files written in another audio format next to the originals: one after another, each in a helper process of its own
/// (`convert_audio`), the bar moving with the time of the file in work. A cancel ends the helper and removes the half-written file.
pub fn convert_audio(cx: &mut App, sources: Vec<std::path::PathBuf>, format: rf_convert::AudioFormat, options: rf_convert::AudioOptions) {
    let title = format!("{} {} → {}", t!("Converting:"), crate::convert_documents::named(&sources), format.label());
    start_logo(cx, title, CardLogo::Convert, move |t| {
        let mut progress = |overall: f32, name: &str| {
            (t.on_progress)(1000, (overall.clamp(0.0, 1.0) * 1000.0) as u32, Some(name.to_string()));
            // (files done: the helper reports the whole's fraction, one file at a time)
            let count = (overall.clamp(0.0, 1.0) * sources.len() as f32) as u64;
            t.report_work(count, sources.len() as u64, WorkUnit::Item);
        };
        let outcomes = crate::convert_audio::convert_files(&sources, format, &options, &t.cancel, &mut progress);
        match crate::convert_documents::failed_message(&failures(&outcomes, format.label())) {
            Some(m) => anyhow::bail!("{m}"),
            // (stopped before every file was done: cancelled, not finished)
            None => Ok(outcomes.len() == sources.len()),
        }
    });
}

/// Tables (CSV, XLSX, ODS, JSON…) into one another, each beside itself, each in a helper process (`convert_table`).
pub fn convert_tables(cx: &mut App, sources: Vec<std::path::PathBuf>, format: rf_convert::TableFormat, options: rf_convert::TableOptions) {
    let title = format!("{} {} → {}", t!("Converting:"), crate::convert_documents::named(&sources), format.label());
    start_logo(cx, title, CardLogo::Convert, move |t| {
        let mut failed: Vec<(String, String)> = Vec::new();
        let n = sources.len() as u32;
        for (i, source) in sources.iter().enumerate() {
            if t.cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            (t.on_progress)(n, i as u32, Some(rf_core::history::display_name(source)));
            t.report_work(i as u64, n as u64, WorkUnit::Item);
            match crate::convert_table::convert_file(source, format, &options, &t.cancel) {
                Ok(Some(_)) => {}
                Ok(None) => return Ok(false),
                Err(e) => {
                    log::warn!("convert to {}: {}: {e:#}", format.label(), source.display());
                    failed.push((rf_core::history::display_name(source), format!("{e:#}")));
                }
            }
        }
        match crate::convert_documents::failed_message(&failed) {
            Some(m) => anyhow::bail!("{m}"),
            None => Ok(true),
        }
    });
}

pub fn delete(cx: &mut App, paths: Vec<std::path::PathBuf>, permanent: bool) {
    delete_ex(cx, paths, permanent, true)
}

pub fn delete_ex(cx: &mut App, paths: Vec<std::path::PathBuf>, permanent: bool, record: bool) {
    let title = if permanent {
        format!("{} {}", t!("Permanently deleting:"), crate::i18n::items(paths.len()))
    } else {
        format!("{} {}", t!("Moving to Trash:"), crate::i18n::items(paths.len()))
    };
    let fast = cx.global::<crate::settings::Settings>().fast_file_ops;
    start_logo(cx, title, CardLogo::Delete, move |t| {
        // permanent: our parallel delete (the shell takes what it can't); recycle bin: the shell
        let r = if permanent && fast {
            rf_linux::fastdelete::delete_permanent(&paths, t.clone(), rf_linux::fastdelete::threads_for(&paths))
        } else {
            fileops::delete_tracked(&paths, permanent, t.clone())
        };
        let pairs = t.results.lock().unwrap().clone();
        if record && !permanent && !pairs.is_empty() {
            crate::undo::push(crate::undo::UndoOp::Recycled { pairs });
        }
        r
    });
}

/// Puts the operations' progress on rfiles' taskbar / dock icon (when it changed by a tenth of
/// a percent or more).
pub fn sync_taskbar(ops: &Entity<Ops>, cx: &mut App) {
    use rf_linux::taskbar_progress::State;
    thread_local! {
        static LAST: std::cell::Cell<State> = const { std::cell::Cell::new(State::None) };
    }
    let state = match ops.read(cx).taskbar() {
        State::Normal(v) => State::Normal((v * 1000.0).round() / 1000.0),
        State::Paused(v) => State::Paused((v * 1000.0).round() / 1000.0),
        State::Error(v) => State::Error((v * 1000.0).round() / 1000.0),
        s => s,
    };
    if LAST.with(|l| l.replace(state)) != state {
        rf_linux::taskbar_progress::set(state);
    }
}

/// Title-bar button (top right, like Files): a spinning loader while work runs — still when
/// every job is paused — the checklist when idle, red when a failure has not been looked at.
/// Click toggles the flyout.
pub fn render_button(ops: &Entity<Ops>, p: &Palette, cx: &App) -> AnyElement {
    let o = ops.read(cx);
    let running = o.running();
    let all_paused = o.all_paused();
    let (open, unseen) = (o.open, o.unseen_failure);
    let ops = ops.clone();
    let color = if unseen { p.danger } else if running > 0 { p.accent } else { p.text };
    // an unseen failure wins over all of it; otherwise the loader says "working" — spinning
    // while something actually runs, still when the whole set is paused
    let icon: AnyElement = if unseen {
        Icon::new(L::CircleAlert).size(px(16.)).into_any_element()
    } else if running == 0 {
        Icon::new(L::ListChecks).size(px(16.)).into_any_element()
    } else if all_paused {
        Icon::new(L::LoaderCircle).size(px(16.)).into_any_element()
    } else {
        Icon::new(L::LoaderCircle)
            .size(px(16.))
            // one turn per 0.9 s, linear (easing wobbles at this size), 30 fps is plenty
            .with_animation(
                "sc-spin",
                Animation::new(Duration::from_millis(900)).repeat().with_max_fps(30.),
                move |el, t| el.rotate(radians(t * 2.0 * std::f32::consts::PI)),
            )
            .into_any_element()
    };
    div()
        .id("status-center")
        // no tooltip while the flyout is open: it would sit on top of the flyout
        .when(!open, |d| d.tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Status Center")).build(w, cx)))
        .relative()
        .size(px(32.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS_SM)
        .text_color(color)
        .when(open, |d| d.bg(p.pressed))
        .when(!open, |d| d.hover(|s| s.bg(p.hover)))
        .active(|s| s.bg(p.pressed))
        .child(icon)
        .when(running > 1, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(2.))
                    .right(px(2.))
                    .min_w(px(14.))
                    .h(px(14.))
                    .px(px(3.))
                    .rounded_full()
                    .bg(p.accent)
                    .text_color(p.accent_text)
                    .text_size(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(running.to_string()),
            )
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            let owner = window.window_handle();
            ops.update(cx, |o, cx| o.toggle(owner, cx))
        })
        .into_any_element()
}

/// Which logo a transfer card wears.
fn logo_for(moving: bool, is_dir: bool) -> CardLogo {
    match (moving, is_dir) {
        (true, true) => CardLogo::DirMove,
        (true, false) => CardLogo::FileMove,
        (false, true) => CardLogo::DirCopy,
        (false, false) => CardLogo::FileCopy,
    }
}

const FILE_MOVE_SVG: &[u8] = include_bytes!("../assets/icons/file-move.svg");
const DIR_MOVE_SVG: &[u8] = include_bytes!("../assets/icons/folder-move.svg");

/// The move logos: vector traces of the original pictures, drawn like the Lucide glyphs —
/// `currentColor` tinted with the same colour, so they match the copy icons in every theme.
fn move_logo(source: &'static [u8], color: gpui_kit::Hsla) -> AnyElement {
    svg()
        .data(source)
        .size(px(16.))
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

/// The Status Center flyout under the title-bar button, with a click-away layer behind it.
pub fn render_flyout(ops: &Entity<Ops>, p: &Palette, top: Pixels, cx: &App) -> Option<AnyElement> {
    let o = ops.read(cx);
    if !o.open || !o.in_window {
        return None;
    }
    let any_finished = o.ops.iter().any(|x| !matches!(x.phase, OpPhase::Running | OpPhase::Pending));
    let mut list = v_flex().gap_1();
    // newest first
    for op in o.ops.iter().rev() {
        list = list.child(render_op(ops, op, p));
    }
    // the heading's second line: how much runs, how fast right now, how long left —
    // the speed summed per unit, the ETA the slowest predictable card sets
    let run: Vec<&OpState> = o.ops.iter().filter(|x| matches!(x.phase, OpPhase::Running | OpPhase::Pending)).collect();
    let stats: Option<String> = (!run.is_empty()).then(|| {
        let mut parts: Vec<String> = vec![format!("{} {}", run.len(), t!("running"))];
        let mut speed: Vec<String> = Vec::new();
        let (mut bytes, mut items, mut eta) = (0.0f64, 0.0f64, 0.0f32);
        for x in run.iter() {
            if x.paused.load(Ordering::Relaxed) {
                continue;
            }
            let elapsed = x.started.elapsed().as_secs_f32();
            match x.unit {
                Some(WorkUnit::Byte) => bytes += x.ema.unwrap_or(0.0),
                Some(WorkUnit::Item) => items += x.ema.unwrap_or(0.0),
                None => {}
            }
            let (frac, have) = if x.work_total > 0 {
                ((x.last_work / x.work_total as f64) as f32, x.ema.unwrap_or(0.0) > 0.0)
            } else if x.total > 0 {
                ((x.done as f32 / x.total as f32).clamp(0.0, 1.0), true)
            } else {
                (0.0, false)
            };
            if have && frac > 0.03 && frac < 1.0 && elapsed > 1.5 {
                eta = eta.max(elapsed * (1.0 - frac) / frac);
            }
        }
        if bytes > 0.0 {
            speed.push(format!("{}{}", rf_core::format::size(bytes as u64), "/s"));
        }
        if items > 0.0 {
            speed.push(format!("{} {}", items as u64, t!("files/s")));
        }
        if !speed.is_empty() {
            parts.push(speed.join(" + "));
        }
        if eta > 0.0 {
            parts.push(format!("{} {}", fmt_duration(eta), t!("left")));
        }
        parts.join(" · ")
    });
    let (close_e, clear_e) = (ops.clone(), ops.clone());
    let body: AnyElement = if o.ops.is_empty() {
        div()
            .py_6()
            .flex()
            .justify_center()
            .text_sm()
            .text_color(p.text_secondary)
            .child(t!("No ongoing file operations"))
            .into_any_element()
    } else {
        // the overlay bar the file lists use: it shows while the list is scrolled, like Explorer's
        div()
            .relative()
            .child(div().id("sc-list").max_h(px(460.)).overflow_y_scroll().track_scroll(&o.scroll).child(list))
            .child(Scrollbar::vertical(&o.scroll).id("sc-scrollbar").mode(cx.global::<crate::settings::Settings>().scrollbar_mode()))
            .into_any_element()
    };
    Some(
        div()
            .absolute()
            .inset_0()
            // click-away layer
            .child(
                div()
                    .id("sc-away")
                    .absolute()
                    .inset_0()
                    // swallow hover and clicks so the file list behind stays inert while the
                    // flyout is up; once it closes the layer is gone and the list reacts again
                    .occlude()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| close_e.update(cx, |o, cx| o.close(cx)))
                    .on_mouse_down(MouseButton::Right, {
                        let e = ops.clone();
                        move |_, _, cx| e.update(cx, |o, cx| o.close(cx))
                    }),
            )
            .child(
                v_flex()
                    .id("sc-flyout")
                    .absolute()
                    .top(top)
                    .right(px(8.))
                    .w(px(400.))
                    .p_1()
                    .rounded(theme::RADIUS)
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.border)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .px_3()
                            .pt_2()
                            .pb_2()
                            .items_center()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(t!("Status Center")))
                                    .when_some(stats, |d, s| d.child(div().text_xs().text_color(p.text_secondary).child(s))),
                            )
                            .child(
                                div()
                                    .id("sc-clear")
                                    .px_2()
                                    .py_1()
                                    .rounded(theme::RADIUS_SM)
                                    .text_xs()
                                    .border_1()
                                    .border_color(p.border)
                                    .when(!any_finished, |d| d.text_color(p.text_tertiary))
                                    .when(any_finished, |d| {
                                        d.hover(|s| s.bg(p.hover))
                                            .active(|s| s.bg(p.pressed))
                                            .on_click(move |_, _, cx| clear_e.update(cx, |o, cx| o.clear_finished(cx)))
                                    })
                                    .child(t!("Clear completed")),
                            ),
                    )
                    .child(body),
            )
            .into_any_element(),
    )
}

fn render_op(ops: &Entity<Ops>, op: &OpState, p: &Palette) -> AnyElement {
    let frac = if op.total > 0 { op.done as f32 / op.total as f32 } else { 0.0 };
    let cancel = op.cancel.clone();
    let pause = op.paused.clone();
    let is_paused = op.paused.load(Ordering::Relaxed);
    let pending = op.phase == OpPhase::Pending;
    // pending cards are part of the operation too: they show the bar and the pause button
    let active = matches!(op.phase, OpPhase::Running | OpPhase::Pending);
    let (ops_e, op_id) = (ops.clone(), op.id);
    let (status, color, icon) = match &op.phase {
        OpPhase::Pending => (
            (if op.moving { t!("Move Pending") } else { t!("Copy Pending") }).to_string(),
            p.text_secondary,
            L::Clock,
        ),
        OpPhase::Running if is_paused => (t!("Paused").to_string(), p.text_secondary, L::Pause),
        OpPhase::Running => {
            let elapsed = op.started.elapsed().as_secs_f32();
            // ETA from the average rate so far; only once there is enough signal
            let eta = (frac > 0.03 && frac < 1.0 && elapsed > 1.5).then(|| elapsed * (1.0 - frac) / frac);
            let text = if op.total == 0 {
                format!("{} {}", elapsed as u64, t!("s"))
            } else {
                let pct = crate::i18n::pct(frac * 100.0);
                match eta {
                    Some(r) => format!("{pct} · {} {}", fmt_duration(r), t!("left")),
                    None => format!("{pct} · {} {}", elapsed as u64, t!("s")),
                }
            };
            (text, p.text_secondary, L::LoaderCircle)
        }
        OpPhase::Done => (match op.ended_at {
            Some(end) => completed_in(end.duration_since(op.started).as_millis() as u64),
            None => t!("Completed").to_string(),
        }, p.accent, L::CircleCheck),
        OpPhase::Cancelled => (t!("Cancelled").to_string(), p.text_secondary, L::CircleSlash),
        OpPhase::Failed(e) => (format!("{} {}", t!("Error:"), crate::i18n::td(e)), p.danger, L::CircleAlert),
    };
    let can_details = !op.samples.is_empty();
    let icon_color = match &op.phase {
        OpPhase::Running => p.accent,
        OpPhase::Done => gpui_kit::rgb(0x30D158).into(),
        _ => color,
    };
    // the card's logo: the kind of work at a glance; other operations keep their phase glyph
    let logo_el: AnyElement = match op.logo {
        Some(CardLogo::FileCopy) => Icon::new(L::Files).size(px(16.)).text_color(icon_color).into_any_element(),
        Some(CardLogo::DirCopy) => Icon::new(L::Folders).size(px(16.)).text_color(icon_color).into_any_element(),
        Some(CardLogo::FileMove) => move_logo(FILE_MOVE_SVG, icon_color),
        Some(CardLogo::DirMove) => move_logo(DIR_MOVE_SVG, icon_color),
        Some(CardLogo::Archive) => Icon::new(L::FileArchive).size(px(16.)).text_color(icon_color).into_any_element(),
        Some(CardLogo::Delete) => Icon::new(L::Trash).size(px(16.)).text_color(icon_color).into_any_element(),
        Some(CardLogo::Convert) => Icon::new(L::FilePen).size(px(16.)).text_color(icon_color).into_any_element(),
        None => Icon::new(icon).size(px(16.)).text_color(icon_color).into_any_element(),
    };
    let row = h_flex()
        .id(("op", op.id as usize))
        .group("op")
        .gap_3()
        .px_3()
        .py_2()
        .items_start()
        .rounded(theme::RADIUS_SM)
        .hover(|s| s.bg(p.hover))
        .child(div().pt(px(2.)).child(logo_el))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().overflow_hidden().text_overflow(crate::theme::ellipsis()).whitespace_nowrap().child(op.title.clone()))
                .when(active, |d| {
                    d.child(
                        div()
                            .h(px(3.))
                            .w_full()
                            .rounded_full()
                            .bg(p.pressed)
                            // pending: an empty track; unknown total (git, network): a short accent segment
                            .child(div().h_full().rounded_full().bg(p.accent).w(relative(if pending { 0.0 } else if op.total == 0 { 0.15 } else { frac.max(0.02) }))),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(p.text_secondary)
                        // no flex_shrink_0: a long error (a path plus a message) wraps onto as
                        // many lines as it needs instead of running past the panel's edge
                        .child(div().text_color(color).child(status))
                        .children(op.current.clone().filter(|_| active).map(|c| {
                            div().flex_1().min_w_0().overflow_hidden().text_overflow(crate::theme::ellipsis()).whitespace_nowrap().child(c)
                        })),
                ),
        )
        .when(active, |d| {
            d.child(
                div()
                    .id(("op-pause", op.id as usize))
                    .size(px(24.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .text_color(p.text_secondary)
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(if is_paused { t!("Resume") } else { t!("Pause") }).build(w, cx))
                    .hover(|s| s.bg(p.pressed))
                    .child(Icon::new(if is_paused { L::Play } else { L::Pause }).size(px(12.)))
                    .on_click({
                        let ops_e = ops.clone();
                        move |_, _, cx| {
                            pause.store(!is_paused, Ordering::Relaxed);
                            ops_e.update(cx, |_, cx| cx.notify());
                        }
                    }),
            )
        })
        .when(can_details, |d| {
            d.child(
                div()
                    .id(("op-details", op.id as usize))
                    .size(px(24.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::RADIUS_SM)
                    .text_color(p.text_secondary)
                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(t!("Details")).build(w, cx))
                    .hover(|s| s.bg(p.pressed))
                    .child(Icon::new(if op.expanded { L::ChevronUp } else { L::ChevronDown }).size(px(12.)))
                    .on_click({
                        let ops_e = ops.clone();
                        move |_, _, cx| {
                            ops_e.update(cx, |o, cx| {
                                if let Some(op) = o.ops.iter_mut().find(|x| x.id == op_id) {
                                    op.expanded = !op.expanded;
                                    cx.notify();
                                }
                            });
                            // the curve slides between progress ticks: the wake-up loop
                            // (idempotent) covers this card and every other one
                            ensure_scroll(ops_e.clone(), cx);
                        }
                    }),
            )
        })
        .child(
            div()
                .id(("op-x", op.id as usize))
                .size(px(24.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .text_color(p.text_secondary)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(if active { t!("Cancel") } else { t!("Close") }).build(w, cx)
                })
                .hover(|s| s.bg(p.pressed))
                .child(Icon::new(L::X).size(px(12.)))
                .on_click(move |_, _, cx| {
                    if active {
                        cancel.store(true, Ordering::Relaxed);
                    } else {
                        ops_e.update(cx, |o, cx| {
                            o.ops.retain(|x| x.id != op_id);
                            cx.notify();
                        })
                    }
                }),
        );
    let mut card = v_flex().child(row);
    if op.expanded && can_details {
        card = card.child(render_details(op, p));
    }
    card.into_any_element()
}

/// While an expanded card's operation runs, wake the graph every 150 ms so the curve slides
/// smoothly between progress ticks. The loop ends by itself when the card collapses, the panel
/// closes, the operation ends or the work is paused.
/// The graph's wake-up: one loop for the app's whole life, awake while a card's
/// details are open over a running operation. The old per-card spawn died on
/// events it should not have seen (a theme switch, a reopened panel), leaving
/// the graph moving only with the cursor; a permanent loop cannot die early.
fn ensure_scroll(entity: Entity<Ops>, cx: &mut App) {
    static SPAWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if SPAWNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            entity.update(cx, |o, cx| {
                let live = o.open && o.ops.iter().any(|x| x.expanded && matches!(x.phase, OpPhase::Running));
                if live {
                    // paused cards keep the graph running: a zero-rate sample each tick
                    // makes the curve fall to 0 and the window slide on
                    for x in o.ops.iter_mut() {
                        if x.expanded && matches!(x.phase, OpPhase::Running) && x.paused.load(Ordering::Relaxed) {
                            x.push_work(Instant::now(), x.last_work, x.unit.unwrap_or(WorkUnit::Byte), x.work_total);
                        }
                    }
                    cx.notify();
                }
            });
            cx.background_executor().timer(Duration::from_millis(150)).await;
        }
    })
    .detach();
}

/// The card's open details: the current and the average speed, how much of the work is done,
/// and the speed curve. The curve fills the plot from the left while the operation is younger
/// than the window; past it the window slides — old speed leaves at the left, new enters at the
/// right. Colors follow the theme, dark and light alike.
fn render_details(op: &OpState, p: &Palette) -> AnyElement {
    let unit = op.unit.unwrap_or(WorkUnit::Byte);
    let running = matches!(op.phase, OpPhase::Running | OpPhase::Pending);
    // a finished operation's curve freezes where its last sample landed
    let now = if running { Instant::now() } else { op.samples.back().map(|s| s.t).unwrap_or(op.started) };
    let cur = if op.paused.load(Ordering::Relaxed) && matches!(op.phase, OpPhase::Running) { 0.0 } else { op.ema.unwrap_or(0.0) };
    let samples: Vec<Sample> = op.samples.iter().copied().collect();
    let avg = speed_chart::average_rate(&samples);
    let (x0, _x1, pts) = speed_chart::graph_points(&samples, now, cur);
    // the axis is pinned: times rebase onto the window's start, so the scale never
    // moves and no tick flickers in or out — 0 s is always the window's left edge
    let curve: Vec<(f64, f64)> = speed_chart::catmull_rom(&pts, 8).into_iter().map(|(t, v)| (t - x0, v)).collect();
    let peak = curve.iter().fold(0.0f64, |m, (_, v)| m.max(*v));
    let (step, top) = speed_chart::axis(peak);
    // TEMP (speed-graph debug): what the plot is asked to draw, at most twice a second
    static LAST_LOG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0) as u64;
    if ms - LAST_LOG.load(std::sync::atomic::Ordering::Relaxed) > 500 {
        LAST_LOG.store(ms, std::sync::atomic::Ordering::Relaxed);
        crate::dbg_log(&format!("draw samples={} pts={} curve={} peak={peak} top={top} cur={cur}", samples.len(), pts.len(), curve.len()));
    }

    let speed_text = |v: f64| match unit {
        WorkUnit::Byte => format!("{}{}", rf_core::format::size(v.max(0.0) as u64), "/s"),
        WorkUnit::Item => format!("{:.1} {}", v.max(0.0), t!("files/s")),
    };
    let done_text = if op.work_total > 0 {
        match unit {
            WorkUnit::Byte => format!("{} {} {}", rf_core::format::size(op.last_work.max(0.0) as u64), t!("of"), rf_core::format::size(op.work_total)),
            WorkUnit::Item => format!("{} {} {}", op.last_work as u64, t!("of"), op.work_total),
        }
    } else {
        String::new()
    };
    let telemetry = h_flex()
        .gap_3()
        .text_xs()
        .text_color(p.text_secondary)
        .child(div().child(format!("{} {}", t!("Current"), speed_text(cur))))
        .child(div().child(format!("{} {}", t!("Average"), speed_text(avg))))
        .when(!done_text.is_empty(), |d| d.child(div().child(done_text)));

    // the plot: gridlines, fill, curve and guide on a canvas; labels, badge are real text
    let (line_c, fill_c, muted_c) = if p.dark {
        (0x38D9FFu32, 0x6366F1u32, 0x94A3B8u32)
    } else {
        (0x005FB8u32, 0x6366F1u32, 0x64748Bu32)
    };

    // the axis speaks in whole numbers of one unit ("15 MB/s", never "14.3 MB/s")
    let (y_scale, axis_unit) = match unit {
        WorkUnit::Byte => {
            if step >= 1e9 {
                (1e9, "GB/s")
            } else if step >= 1e6 {
                (1e6, "MB/s")
            } else if step >= 1e3 {
                (1e3, "KB/s")
            } else {
                (1.0, "B/s")
            }
        }
        WorkUnit::Item => (1.0, t!("files/s")),
    };
    let y_label = |v: f64| format!("{} {}", (v / y_scale).round() as u64, axis_unit);
    let mut y_labels: Vec<String> = Vec::new();
    let mut v = top;
    while v > -1e-9 {
        y_labels.push(if v <= 1e-9 { "0".to_string() } else { y_label(v) });
        v -= step;
    }
    // the time ticks: fixed at 0 s…35 s, every 5 s, at the same place always
    let mut x_labels: Vec<(f32, String)> = Vec::new();
    let mut v = 0.0;
    while v <= speed_chart::WINDOW + 1e-9 {
        x_labels.push(((v / speed_chart::WINDOW) as f32, format!("{}{}", v as i64, t!("s"))));
        v += 5.0;
    }
    let (lx, ly) = curve.last().copied().unwrap_or((0.0, 0.0));
    let fx = ((lx / speed_chart::WINDOW) as f32).clamp(0.02, 0.98);
    let fy = (1.0 - (ly / top).clamp(0.0, 1.0)) as f32;

    let plot = div()
        // no flex_1 here: a column-flex child with flex-basis 0 collapses, and the
        // absolute children (canvas, badge) then inherit the collapsed height
        .relative()
        .h(px(96.))
        .child(
            // the plot as SVG: crisp at any scale, its colors from the theme. The element
            // paints only when a text color is set (it stands in for currentColor).
            svg()
                .data(speed_chart::svg(&curve, 0.0, speed_chart::WINDOW, top, lx, ly, step, line_c, fill_c, muted_c).as_bytes())
                .text_color(p.text)
                .w_full()
                .h_full(),
        )
        // the badge over the current point: the speed right now, in the reference's box
        .child(
            div()
                .absolute()
                .left(relative(fx))
                .top(relative(fy))
                .ml(px(-36.))
                .mt(px(-26.))
                .w(px(72.))
                .flex()
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .border_1()
                .border_color(if p.dark { gpui_kit::rgb(0x475569).into() } else { p.border })
                .bg(if p.dark { gpui_kit::rgb(0x1E293B) } else { gpui_kit::rgb(0xFFFFFF) })
                .child(div().text_xs().text_color(p.text).child(speed_text(cur))),
        );
    let chart = h_flex()
        // the y-label column lines up with the plot's top, not the middle of the row
        .items_start()
        .gap_2()
        .child(
            div()
                .w(px(64.))
                .h(px(96.))
                .flex()
                .flex_col()
                .items_end()
                .justify_between()
                .text_xs()
                .text_color(p.text_secondary)
                .children(y_labels.into_iter().map(|l| div().child(l))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0()
                .child(plot)
                .child(
                    div()
                        .relative()
                        .h(px(14.))
                        .text_xs()
                        .text_color(p.text_secondary)
                        .children(
                            // a fixed width, centred on the tick: an absolute label may only use
                            // the space right of its `left`, so "30s" used to wrap to "3/0/s".
                            // The edge ticks anchor to their side instead, staying inside the row.
                            x_labels.into_iter().map(|(f, l)| {
                                let d = div().absolute().w(px(40.)).flex().justify_center().child(l);
                                if f <= 0.05 {
                                    d.left(px(0.))
                                } else if f >= 0.95 {
                                    d.right(px(0.))
                                } else {
                                    d.left(relative(f)).ml(px(-20.))
                                }
                            }),
                        ),
                ),
        );
    v_flex().gap_1().px_3().pb_2().child(telemetry).child(chart).into_any_element()
}



/// "~45 sn", "~3 dk", "~1 sa 5 dk" (rounded; it is an estimate).
fn fmt_duration(secs: f32) -> String {
    fmt_duration_with(secs, (crate::t!("s"), crate::t!("min"), crate::t!("h")))
}

/// "Completed in 200 ms": a finished job says how long it ran (upstream rustyfiles), the time
/// inside the text for the same reason as the estimate below — each language puts its words where
/// they belong.
fn completed_in(ms: u64) -> String {
    let took = took_text_with(ms, (crate::t!("s"), crate::t!("min"), crate::t!("h")), rf_core::format::decimal_mark());
    t!("Completed in {t}", t = took)
}

/// The exact time a finished job ran: milliseconds under a second, one decimal under ten seconds,
/// then whole seconds, minutes and hours. Unlike `fmt_duration` this is a measurement, not an
/// estimate, so there is no "~". Pure: the unit labels and the decimal separator are parameters.
fn took_text_with(ms: u64, (sec, min, hour): (&str, &str, &str), dec: char) -> String {
    if ms < 1000 {
        return format!("{ms} ms");
    }
    if ms < 10_000 {
        let tenths = (ms + 50) / 100;
        return format!("{}{dec}{} {sec}", tenths / 10, tenths % 10);
    }
    let s = (ms + 500) / 1000;
    match s {
        0..=59 => format!("{s} {sec}"),
        60..=3599 if s % 60 == 0 => format!("{} {min}", s / 60),
        60..=3599 => format!("{} {min} {} {sec}", s / 60, s % 60),
        _ => {
            let m = (s + 30) / 60;
            if m % 60 == 0 { format!("{} {hour}", m / 60) } else { format!("{} {hour} {} {min}", m / 60, m % 60) }
        }
    }
}

/// Unit labels are parameters so the formatting is testable without the global language.
fn fmt_duration_with(secs: f32, (sec, min, hour): (&str, &str, &str)) -> String {
    let s = secs.max(1.0).round() as u64;
    if s < 60 {
        return format!("~{s} {sec}");
    }
    // round to whole minutes first, then roll over (3590 s is "~1 sa", never "~60 dk")
    let total_min = (s + 30) / 60;
    if total_min < 60 {
        format!("~{total_min} {min}")
    } else {
        format!("~{} {hour} {} {min}", total_min / 60, total_min % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::{OpPhase, OpState, fmt_duration_with, took_text_with};
    use crate::speed_chart;
    use rf_linux::fileops::WorkUnit;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    #[test]
    fn a_finished_job_says_how_long_it_took() {
        // upstream rustyfiles
        let t = |ms| took_text_with(ms, ("s", "min", "h"), '.');
        assert_eq!(t(0), "0 ms");
        assert_eq!(t(200), "200 ms");
        assert_eq!(t(999), "999 ms");
        assert_eq!(t(1000), "1.0 s");
        assert_eq!(t(4249), "4.2 s");
        assert_eq!(t(9_960), "10.0 s");
        assert_eq!(t(10_000), "10 s");
        assert_eq!(t(42_400), "42 s");
        assert_eq!(t(60_000), "1 min");
        assert_eq!(t(185_000), "3 min 5 s");
        assert_eq!(t(3_600_000), "1 h");
        assert_eq!(t(3_720_000), "1 h 2 min");
        assert_eq!(took_text_with(4249, ("sn", "dk", "sa"), ','), "4,2 sn");
    }

    fn dummy_op() -> OpState {
        OpState {
            id: 1,
            title: String::new(),
            total: 0,
            done: 0,
            current: None,
            phase: OpPhase::Running,
            cancel: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            ended_at: None,
            src: None,
            moving: false,
            ended: false,
            ended_ok: false,
            samples: Default::default(),
            unit: None,
            work_total: 0,
            last_work: 0.0,
            ema: None,
            logo: None,
            expanded: false,
        }
    }

    #[test]
    fn the_samples_track_a_changing_speed() {
        let base = Instant::now();
        let mut op = dummy_op();
        op.push_work(base, 0.0, WorkUnit::Byte, 10_000);
        // 10 KB/s for the first tenth of a second, then 20 KB/s
        op.push_work(base + Duration::from_millis(100), 1_000.0, WorkUnit::Byte, 10_000);
        op.push_work(base + Duration::from_millis(200), 3_000.0, WorkUnit::Byte, 10_000);
        assert_eq!(op.unit, Some(WorkUnit::Byte));
        assert_eq!(op.work_total, 10_000);
        let ema = op.ema.unwrap();
        assert!(ema > 10_000.0 && ema < 20_000.0, "the smoothed speed sits between the two: {ema}");
        // and the curve it draws is not flat: the two rates land at different heights
        let samples: Vec<speed_chart::Sample> = op.samples.iter().copied().collect();
        let (_, _, pts) = speed_chart::graph_points(&samples, base + Duration::from_millis(200), ema);
        let curve = speed_chart::catmull_rom(&pts, 4);
        let heights: Vec<f64> = curve.iter().map(|&(_, v)| v).collect();
        assert!(heights.windows(2).any(|w| (w[0] - w[1]).abs() > 1.0), "the curve moves: {heights:?}");
        // a counter that goes backwards (the next archive's bytes) is not a sample
        op.push_work(base + Duration::from_millis(300), 50.0, WorkUnit::Byte, 10_000);
        assert_eq!(op.samples.len(), 3);
    }

    #[test]
    fn durations() {
        let u = ("sn", "dk", "sa");
        assert_eq!(fmt_duration_with(0.2, u), "~1 sn");
        assert_eq!(fmt_duration_with(45.0, u), "~45 sn");
        assert_eq!(fmt_duration_with(150.0, u), "~3 dk");
        assert_eq!(fmt_duration_with(3580.0, u), "~1 sa 0 dk");
        assert_eq!(fmt_duration_with(3900.0, u), "~1 sa 5 dk");
    }
}

// ---------- the flyout ----------

/// Keeps the in-window flyout in step with `Ops::open` (call from an observer of the ops entity).
pub fn sync_popup(ops: &Entity<Ops>, cx: &mut App) {
    let (open, in_window) = {
        let o = ops.read(cx);
        (o.open, o.in_window)
    };
    if open != in_window {
        ops.update(cx, |o, cx| {
            o.in_window = open;
            cx.notify();
        });
    }
}
