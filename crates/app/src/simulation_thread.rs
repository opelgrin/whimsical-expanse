//! Running the world on its own thread.
//!
//! The simulation thread owns the [`World`]. Other threads reach it only through
//! two small shared slots, each behind a short-lived lock:
//!
//! - **controls** (speed, single steps, fast-forward, shutdown), where the
//!   latest request wins, so no backlog of commands can build up;
//! - **the snapshot feed**, whose latest [`SnapshotPair`] replaces any not yet
//!   taken.
//!
//! No lock is ever held while a tick runs or while presentation draws, so a slow
//! tick never stalls rendering.

use std::num::NonZeroU64;
use std::panic;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use expanse_core::time::Tick;
use expanse_sim::{Snapshot, World};

use crate::pacer::{Speed, TickPacer};

/// A handle to a world running on its own dedicated thread.
///
/// Dropping the handle stops the thread and waits for it.
#[derive(Debug)]
pub struct SimulationHandle {
    slots: Arc<Slots>,
    thread: Option<JoinHandle<()>>,
}

/// The state shared between the handle and the simulation thread: one slot per
/// direction, each a mutex with a condvar to wake the side that is waiting.
#[derive(Debug)]
struct Slots {
    controls: Mutex<Controls>,
    controls_changed: Condvar,
    feed: Mutex<SnapshotFeed>,
    feed_changed: Condvar,
}

/// Maximum ticks run in one fast-forward batch before publishing a snapshot
/// and re-checking controls, so the window stays responsive and Stop/Pause
/// takes effect promptly.
const FAST_FORWARD_BATCH: u64 = 1_000;

/// Inbox, from the handle to the simulation. The latest request wins, so there
/// is never a backlog of commands.
#[derive(Debug)]
struct Controls {
    mode: Mode,
    shutdown: bool,
}

/// What the simulation is asked to do. Each request replaces it, so requests
/// can never contradict one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Run ticks at the pace of the speed. While paused, wait for a request.
    Running(Speed),
    /// Paused, with single steps still to run.
    Stepping(NonZeroU64),
    /// Run ticks in batches, as fast as possible, until this tick, then pause.
    FastForward(Tick),
}

/// How the simulation runs, as its controls were last set: by a request, or by
/// the simulation itself, which pauses once a fast-forward reaches its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// Running at this speed, or paused. Single steps still to run count as
    /// paused.
    AtSpeed(Speed),
    /// Running as fast as possible until this tick, then pausing.
    FastForwarding(Tick),
}

impl From<Mode> for RunState {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Running(speed) => Self::AtSpeed(speed),
            Mode::Stepping(_) => Self::AtSpeed(Speed::Paused),
            Mode::FastForward(target) => Self::FastForwarding(target),
        }
    }
}

/// The ticks the simulation thread runs next, taken from the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    /// The ticks due at the pace of this speed.
    Paced(Speed),
    /// This many ticks, at once.
    Ticks(u64),
}

impl Work {
    /// The speed that the pacer and presentation follow. Single steps and
    /// fast-forward batches are shown at the paused pace.
    const fn pace(self) -> Speed {
        match self {
            Self::Paced(speed) => speed,
            Self::Ticks(_) => Speed::Paused,
        }
    }
}

impl Controls {
    /// Takes the work that the controls ask for when the world is at `tick`.
    ///
    /// Work that completes a request returns the mode to paused as it is
    /// taken, before it runs: the single steps, and the fast-forward batch
    /// that reaches the target. A request made once their snapshot is
    /// published then applies to the paused simulation.
    fn take_work(&mut self, tick: Tick) -> Work {
        match self.mode {
            Mode::Running(speed) => Work::Paced(speed),
            Mode::Stepping(steps) => {
                self.mode = Mode::Running(Speed::Paused);
                Work::Ticks(steps.get())
            }
            Mode::FastForward(target) => {
                let remaining = target.count().saturating_sub(tick.count());
                if remaining <= FAST_FORWARD_BATCH {
                    self.mode = Mode::Running(Speed::Paused);
                }
                Work::Ticks(remaining.min(FAST_FORWARD_BATCH))
            }
        }
    }
}

/// Outbox, from the simulation to the handle: the latest snapshots, and whether
/// more will ever follow.
///
/// `closed` lives under the same lock as `latest` so that a waiter checking both
/// and then sleeping cannot miss the wake-up that closes the feed.
#[derive(Debug)]
struct SnapshotFeed {
    latest: SnapshotPair,
    closed: bool,
}

/// The snapshots of the world's last two ticks, published together.
///
/// Presentation draws one tick behind, between `previous` and `current`. The
/// pair is replaced as a whole, so the two ticks are always consecutive, even
/// when several ticks run between publications.
#[derive(Debug, Clone)]
pub struct SnapshotPair {
    /// The snapshot one tick before `current`. Before the first tick, the same
    /// as `current`.
    pub previous: Arc<Snapshot>,
    /// The most recent snapshot.
    pub current: Arc<Snapshot>,
    published_at: Instant,
    tick_length: Duration,
}

impl SnapshotPair {
    /// How far presentation should be from `previous` to `current` at `now`:
    /// 0 when the pair is published, or earlier, and 1 one tick later. It keeps
    /// growing past 1 if the next pair is late; the renderer's
    /// [`Interpolation`](expanse_render::Interpolation) clamps it, so nothing is
    /// drawn beyond `current`.
    #[must_use]
    pub fn progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.published_at);
        elapsed.as_secs_f32() / self.tick_length.as_secs_f32()
    }
}

impl SimulationHandle {
    /// Starts running `world` at `speed`, pacing ticks with `pacer`.
    ///
    /// # Panics
    ///
    /// Panics if the operating system cannot start a thread.
    #[must_use]
    pub fn spawn(world: World, pacer: TickPacer, speed: Speed) -> Self {
        let initial = Arc::new(world.snapshot());
        let slots = Arc::new(Slots {
            controls: Mutex::new(Controls {
                mode: Mode::Running(speed),
                shutdown: false,
            }),
            controls_changed: Condvar::new(),
            feed: Mutex::new(SnapshotFeed {
                latest: SnapshotPair {
                    previous: Arc::clone(&initial),
                    current: initial,
                    published_at: now(),
                    tick_length: pacer.tick_length_on_screen(speed),
                },
                closed: false,
            }),
            feed_changed: Condvar::new(),
        });
        let thread_slots = Arc::clone(&slots);
        #[expect(
            clippy::disallowed_methods,
            reason = "the simulation thread lives as long as the world, unlike pool work"
        )]
        let thread = thread::Builder::new()
            .name("simulation".into())
            .spawn(move || {
                let _close = CloseFeedOnExit(&thread_slots);
                run(&thread_slots, world, pacer, speed);
            })
            .expect("the simulation thread can be started");
        Self {
            slots,
            thread: Some(thread),
        }
    }

    /// Selects the simulation speed, cancelling any single steps or
    /// fast-forward not yet run.
    pub fn set_speed(&self, speed: Speed) {
        self.update_controls(|controls| controls.mode = Mode::Running(speed));
    }

    /// Requests one more tick. Only has an effect while paused.
    pub fn step(&self) {
        self.update_controls(|controls| {
            controls.mode = match controls.mode {
                Mode::Running(Speed::Paused) => Mode::Stepping(NonZeroU64::MIN),
                Mode::Stepping(steps) => Mode::Stepping(steps.saturating_add(1)),
                running_or_fast_forwarding => running_or_fast_forwarding,
            };
        });
    }

    /// Runs as fast as possible until `target`, then pauses. Replaces any
    /// single steps not yet run.
    pub fn fast_forward_to(&self, target: Tick) {
        self.update_controls(|controls| controls.mode = Mode::FastForward(target));
    }

    /// How the simulation runs now. A request shows here as soon as it is
    /// made; a fast-forward shows as paused once its last batch has started.
    #[must_use]
    pub fn run_state(&self) -> RunState {
        lock(&self.slots.controls).mode.into()
    }

    /// The most recently published snapshots.
    #[must_use]
    pub fn latest_snapshots(&self) -> SnapshotPair {
        lock(&self.slots.feed).latest.clone()
    }

    /// Waits until a pair whose current snapshot is at `tick` or later is
    /// published, and returns it. Returns `None` if the simulation stopped
    /// before reaching `tick`.
    #[must_use]
    pub fn wait_for_tick(&self, tick: Tick) -> Option<SnapshotPair> {
        let mut feed = lock(&self.slots.feed);
        loop {
            if feed.latest.current.tick >= tick {
                return Some(feed.latest.clone());
            }
            if feed.closed {
                return None;
            }
            feed = self
                .slots
                .feed_changed
                .wait(feed)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Stops the simulation and waits for its thread to finish.
    ///
    /// # Panics
    ///
    /// Re-raises a panic that happened on the simulation thread.
    pub fn shutdown(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        self.update_controls(|controls| controls.shutdown = true);
        if let Some(thread) = self.thread.take()
            && let Err(payload) = thread.join()
            && !thread::panicking()
        {
            panic::resume_unwind(payload);
        }
    }

    fn update_controls(&self, change: impl FnOnce(&mut Controls)) {
        change(&mut lock(&self.slots.controls));
        self.slots.controls_changed.notify_one();
    }
}

impl Drop for SimulationHandle {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

/// Closes the snapshot feed when the thread exits, even by panicking, so that
/// waiters never block forever.
struct CloseFeedOnExit<'a>(&'a Slots);

impl Drop for CloseFeedOnExit<'_> {
    fn drop(&mut self) {
        lock(&self.0.feed).closed = true;
        self.0.feed_changed.notify_all();
    }
}

/// The simulation thread's loop. `speed` is the speed it was spawned at.
fn run(slots: &Slots, mut world: World, mut pacer: TickPacer, speed: Speed) {
    let mut pace = speed;
    let mut last_update = now();
    loop {
        // Read the controls. While they ask only to keep running at the current
        // pace, sleep until the next tick is due or, while paused, until a
        // request arrives.
        let work = {
            let mut controls = lock(&slots.controls);
            if !controls.shutdown && controls.mode == Mode::Running(pace) {
                controls = match pacer.time_until_next_tick(pace) {
                    Some(wait) => {
                        slots
                            .controls_changed
                            .wait_timeout(controls, wait)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0
                    }
                    None => slots
                        .controls_changed
                        .wait(controls)
                        .unwrap_or_else(PoisonError::into_inner),
                };
            }
            if controls.shutdown {
                return;
            }
            controls.take_work(world.tick())
        };

        let update = now();
        let elapsed = update - last_update;
        last_update = update;
        if work.pace() != pace {
            // Time owed at the old pace, or spent paused, is not caught up.
            pacer.reset();
            pace = work.pace();
        }

        let due = match work {
            Work::Paced(speed) => pacer.due_ticks(elapsed, speed),
            Work::Ticks(ticks) => ticks,
        };
        if due == 0 {
            continue;
        }
        // Only this thread publishes, so the feed still holds the snapshot of
        // `world` as it is now.
        let published = Arc::clone(&lock(&slots.feed).latest.current);
        let (previous, current) = advance(&mut world, due, published);
        lock(&slots.feed).latest = SnapshotPair {
            previous,
            current,
            published_at: now(),
            tick_length: pacer.tick_length_on_screen(pace),
        };
        slots.feed_changed.notify_all();
    }
}

/// Advances `world` by `ticks`, at least one, and returns the snapshots of its
/// last two ticks. `published` is the snapshot of `world` before advancing, so
/// a single tick needs only one new snapshot.
fn advance(
    world: &mut World,
    ticks: u64,
    published: Arc<Snapshot>,
) -> (Arc<Snapshot>, Arc<Snapshot>) {
    debug_assert!(ticks > 0, "advancing by zero ticks publishes nothing new");
    for _ in 1..ticks {
        world.advance();
    }
    let previous = if ticks > 1 {
        Arc::new(world.snapshot())
    } else {
        published
    };
    world.advance();
    (previous, Arc::new(world.snapshot()))
}

#[expect(
    clippy::disallowed_methods,
    reason = "real-time pacing and the publication times of snapshots read the wall clock"
)]
fn now() -> Instant {
    Instant::now()
}

/// Locks a mutex, ignoring poisoning. Slots state is only ever replaced whole,
/// so a panic elsewhere cannot leave it half-updated.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use expanse_core::time::{Calendar, Season};
    use expanse_sim::WorldConfig;
    use expanse_terrain::{BiomeIndex, Fields, Movement, Terrain, Tile, VisionObstruction};

    use super::*;

    fn world() -> World {
        let fields = Fields {
            elevation: 0,
            winter_temperature: 0,
            summer_temperature: 0,
            moisture: 0,
            vegetation: 0,
        };
        let surface = Terrain::new(1, 1, |_| {
            Tile::new(
                fields,
                BiomeIndex(0),
                Movement::CLEAR,
                VisionObstruction::NONE,
            )
        })
        .expect("a terrain with tiles");
        let config = WorldConfig {
            seed: 11,
            ticks_per_step: 3,
            calendar: Calendar::new(100, 10, Season::Spring).expect("valid calendar"),
        };
        World::new(config, surface).expect("valid config")
    }

    /// Catches a thread that advances the world differently from running it
    /// directly: ticks run while paused, steps lost or doubled, or a snapshot of
    /// the wrong state.
    #[test]
    fn stepping_while_paused_matches_running_the_world_directly() {
        let steps = 25;
        let simulation = SimulationHandle::spawn(
            world(),
            TickPacer::new(20, Duration::from_millis(250)),
            Speed::Paused,
        );
        for _ in 0..steps {
            simulation.step();
        }
        let snapshots = simulation
            .wait_for_tick(Tick::new(steps))
            .expect("the simulation is running");

        let mut direct = world();
        for _ in 0..steps {
            direct.advance();
        }
        assert_eq!(*snapshots.current, direct.snapshot());
        simulation.shutdown();
    }

    /// Catches a previous snapshot taken at the wrong tick when several ticks
    /// run at once, which would make entities jump instead of moving smoothly.
    #[test]
    fn the_published_pair_is_the_last_two_ticks() {
        for ticks in [1, 2, 5] {
            let mut advanced = world();
            let published = Arc::new(advanced.snapshot());
            let (previous, current) = advance(&mut advanced, ticks, published);

            let mut direct = world();
            for _ in 1..ticks {
                direct.advance();
            }
            assert_eq!(*previous, direct.snapshot(), "{ticks} ticks");
            direct.advance();
            assert_eq!(*current, direct.snapshot(), "{ticks} ticks");
        }
    }

    /// Catches progress measured against the wrong tick length or from the
    /// wrong instant, or negative for a frame timed just before publication.
    #[test]
    fn progress_is_the_fraction_of_a_tick_since_publication() {
        let snapshot = Arc::new(world().snapshot());
        let published_at = now();
        let pair = SnapshotPair {
            previous: Arc::clone(&snapshot),
            current: snapshot,
            published_at,
            tick_length: Duration::from_secs(2),
        };
        let after = |millis| published_at + Duration::from_millis(millis);
        assert_eq!(pair.progress(published_at), 0.0);
        assert_eq!(pair.progress(after(500)), 0.25);
        assert_eq!(pair.progress(after(2000)), 1.0);

        let early = SnapshotPair {
            published_at: after(500),
            ..pair
        };
        assert_eq!(early.progress(published_at), 0.0);
    }

    /// Catches work that completes a request but leaves its mode in place,
    /// so a step requested once that work's snapshot is published would be
    /// ignored; and a fast-forward batch that overshoots its target.
    #[test]
    fn taking_the_work_that_completes_a_request_returns_to_paused() {
        let target = Tick::new(FAST_FORWARD_BATCH + 500);
        let mut controls = Controls {
            mode: Mode::FastForward(target),
            shutdown: false,
        };
        assert_eq!(
            controls.take_work(Tick::ZERO),
            Work::Ticks(FAST_FORWARD_BATCH)
        );
        assert_eq!(controls.mode, Mode::FastForward(target));
        assert_eq!(
            controls.take_work(Tick::new(FAST_FORWARD_BATCH)),
            Work::Ticks(500)
        );
        assert_eq!(controls.mode, Mode::Running(Speed::Paused));

        // A target already passed runs nothing and pauses.
        controls.mode = Mode::FastForward(Tick::new(10));
        assert_eq!(controls.take_work(Tick::new(20)), Work::Ticks(0));
        assert_eq!(controls.mode, Mode::Running(Speed::Paused));

        controls.mode = Mode::Stepping(NonZeroU64::new(3).expect("non-zero"));
        assert_eq!(controls.take_work(Tick::new(20)), Work::Ticks(3));
        assert_eq!(controls.mode, Mode::Running(Speed::Paused));

        controls.mode = Mode::Running(Speed::Fast);
        assert_eq!(controls.take_work(Tick::new(20)), Work::Paced(Speed::Fast));
        assert_eq!(controls.mode, Mode::Running(Speed::Fast));
    }

    /// Catches a fast-forward that stops early, overshoots the target tick,
    /// leaves the simulation running instead of pausing, or diverges from
    /// advancing the world directly.
    #[test]
    fn fast_forwarding_runs_to_the_target_tick_and_pauses() {
        let target = 2_500;
        let simulation = SimulationHandle::spawn(
            world(),
            TickPacer::new(20, Duration::from_millis(250)),
            Speed::Paused,
        );
        simulation.fast_forward_to(Tick::new(target));
        let snapshots = simulation
            .wait_for_tick(Tick::new(target))
            .expect("the simulation is running");
        assert_eq!(snapshots.current.tick, Tick::new(target));
        assert_eq!(simulation.run_state(), RunState::AtSpeed(Speed::Paused));

        let mut direct = world();
        for _ in 0..target {
            direct.advance();
        }
        assert_eq!(*snapshots.current, direct.snapshot());

        // Fast-forward paused on arrival, so a single step advances by 1 tick.
        simulation.step();
        let after_step = simulation
            .wait_for_tick(Tick::new(target + 1))
            .expect("the simulation is running");
        assert_eq!(after_step.current.tick, Tick::new(target + 1));
        simulation.shutdown();
    }
}
