//! Plays a video: one thread makes pictures, another one sound, and the sound sets the time.

use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use crate::{
    container::{self, Result},
    draw,
    sound::Sound,
    source::{Picture, Pictures},
    speaker::Speaker,
};

/// Pictures that are ready before their time.
const AHEAD: usize = 4;
/// If pictures are later than this, some are left out.
const TOO_LATE: f64 = 0.5;

/// Pixels, and their width and height.
type Drawing = ((u32, u32), Vec<u8>);

/// A picture, and how it looks in the size that the editor wants, if that is known already.
pub struct Frame {
    picture: Picture,
    drawing: Mutex<Option<Drawing>>,
}

impl Frame {
    fn new(picture: Picture) -> Arc<Frame> {
        Arc::new(Frame { picture, drawing: Mutex::default() })
    }

    /// Takes the pixels, or makes them. Waits if another thread is making them.
    pub fn draw(&self, turns: usize, size: (u32, u32)) -> Result<Vec<u8>> {
        let ready = self.drawing.lock().unwrap_or_else(|broken| broken.into_inner()).take();
        match ready.filter(|(ready, _)| *ready == size) {
            Some((_, pixels)) => Ok(pixels),
            None => draw::picture(&self.picture, turns, size),
        }
    }

    fn draw_ahead(&self, turns: usize, size: (u32, u32)) {
        let mut drawing = self.drawing.lock().unwrap_or_else(|broken| broken.into_inner());
        if drawing.as_ref().is_none_or(|(ready, _)| *ready != size) {
            *drawing = draw::picture(&self.picture, turns, size).ok().map(|pixels| (size, pixels));
        }
    }
}

#[derive(Default)]
struct State {
    playing: bool,
    /// The time in the video, in seconds, when the clock was set, and when that was.
    set: f64,
    since: Option<Instant>,
    /// Counts the jumps to other times, so that nothing from before one is used after it.
    jump: u64,
    ready: VecDeque<Arc<Frame>>,
    current: Option<Arc<Frame>>,
    /// The size that the editor asked for last.
    size: (u32, u32),
    /// Whether the pictures for the last jump are not there yet.
    waiting: bool,
    ended: bool,
    problem: Option<String>,
    /// A thread failed, so nothing new will come.
    broken: bool,
    volume: f32,
    /// The file was closed.
    done: bool,
}

impl State {
    fn now(&self) -> f64 {
        self.set + self.since.filter(|_| self.playing).map_or(0., |since| since.elapsed().as_secs_f64())
    }

    fn set_clock(&mut self, to: f64) {
        self.set = to;
        self.since = Some(Instant::now());
    }

    /// Sets the clock by the sound that is heard now.
    fn follow(&mut self, heard: f64) {
        let now = self.now();
        let wrong = heard - now;
        if wrong < -0.1 {
            // Speakers may start late. The pictures wait for them instead of going back.
            self.set = now;
            self.since = Some(Instant::now() + Duration::from_secs_f64(-wrong));
        } else {
            // Small differences go away slowly, which nobody sees.
            self.set_clock(if wrong > 0.1 { heard } else { now + wrong * 0.1 });
        }
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(state).unwrap_or_else(|broken| broken.into_inner())
    }
}

pub struct Player {
    shared: Arc<Shared>,
    pub duration: f64,
    pub has_sound: bool,
    pub turns: usize,
    /// The size to show it in.
    pub size: (f32, f32),
}

/// What there is to see.
pub struct View {
    /// None if it cannot be shown.
    pub picture: Option<Arc<Frame>>,
    pub at: f64,
    pub playing: bool,
    /// When this changes, if it does.
    pub again: Option<Duration>,
}

impl Player {
    /// Opens a video and waits for its first picture.
    pub fn open(path: &Path) -> Result<Player> {
        let (pictures, sound) = container::open(path)?;
        let (turns, stretch, duration) = (pictures.turns, pictures.stretch, pictures.duration);
        let pictures = Pictures::new(pictures)?;
        // A video whose sound is not supported still has something to see.
        let sound = sound.and_then(|track| Sound::new(track).ok());
        let has_sound = sound.is_some();
        let state = State { waiting: true, volume: 1., jump: 1, ..Default::default() };
        let shared = Arc::new(Shared { state: Mutex::new(state), changed: Condvar::new() });
        let mut player = Player { shared: shared.clone(), duration, has_sound, turns, size: (0., 0.) };
        start(&shared, move |shared| make_pictures(shared, pictures))?;
        start(&shared, move |shared| draw_ahead(shared, turns))?;
        if let Some(sound) = sound {
            start(&shared, move |shared| make_sound(shared, sound))?;
        }
        let mut state = shared.lock();
        while state.ready.is_empty() && !state.ended {
            state = shared.wait(state);
        }
        let Some(first) = state.ready.front().cloned() else {
            let problem = state.problem.take().unwrap_or("it has no pictures".into());
            drop(state);
            return Err(problem);
        };
        state.waiting = false;
        state.current = Some(first.clone());
        drop(state);
        let (width, height) = ((first.picture.width as f64 * stretch) as f32, first.picture.height as f32);
        player.size = if turns % 2 == 1 { (height, width) } else { (width, height) };
        Ok(player)
    }

    pub fn play(&self, on: bool) {
        let mut state = self.shared.lock();
        if state.playing == on {
            return;
        }
        let now = state.now();
        state.playing = on;
        state.set_clock(now);
        if on && now >= self.duration - 0.05 {
            self.jump(&mut state, 0.);
        }
        self.shared.changed.notify_all();
    }

    pub fn seek(&self, to: f64) {
        let mut state = self.shared.lock();
        self.jump(&mut state, to.clamp(0., self.duration.max(0.)));
        self.shared.changed.notify_all();
    }

    fn jump(&self, state: &mut State, to: f64) {
        state.jump += 1;
        state.ready.clear();
        state.waiting = true;
        state.ended = state.broken;
        state.set_clock(to);
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.lock().volume = volume.clamp(0., 1.);
    }

    pub fn look(&self, size: (u32, u32)) -> View {
        let mut state = self.shared.lock();
        let state = &mut *state;
        if state.size != size {
            state.size = size;
            self.shared.changed.notify_all();
        }
        if state.waiting && (!state.ready.is_empty() || state.ended) {
            // The first one after a jump counts, even if the exact time has none.
            state.waiting = false;
            state.current = state.ready.pop_front().or(state.current.take());
            let now = state.now().max(state.set);
            state.set_clock(if state.playing { state.set } else { now });
            self.shared.changed.notify_all();
        }
        let now = state.now();
        while !state.waiting && state.ready.front().is_some_and(|frame| frame.picture.at <= now) {
            state.current = state.ready.pop_front();
            self.shared.changed.notify_all();
        }
        let is_over = state.ended && state.ready.is_empty() && !state.waiting && now >= self.duration;
        if state.playing && is_over {
            state.playing = false;
            state.set_clock(self.duration);
            self.shared.changed.notify_all();
        }
        let at = state.now().clamp(0., self.duration.max(0.));
        let again = (state.playing || state.waiting).then(|| {
            let next = state.ready.front().map(|frame| frame.picture.at - now);
            Duration::from_secs_f64(next.filter(|_| !state.waiting).unwrap_or(0.01).clamp(0.002, 0.1))
        });
        View { picture: state.current.clone(), at, playing: state.playing, again }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().done = true;
        self.shared.changed.notify_all();
    }
}

fn start(shared: &Arc<Shared>, run: impl FnOnce(&Shared) + Send + 'static) -> Result<()> {
    /// Tells the others if a decoder fails in a way that nobody expected.
    struct Guard(Arc<Shared>);
    impl Drop for Guard {
        fn drop(&mut self) {
            if thread::panicking() {
                let mut state = self.0.lock();
                state.ended = true;
                state.broken = true;
                state.problem = Some("the video cannot be decoded".into());
                self.0.changed.notify_all();
            }
        }
    }
    let shared = shared.clone();
    let thread = thread::Builder::new().stack_size(16 << 20);
    let started = thread.spawn(move || {
        let guard = Guard(shared);
        run(&guard.0);
    });
    started.map(drop).map_err(|error| error.to_string())
}

fn make_pictures(shared: &Shared, mut pictures: Pictures) {
    // The first jump is the one to the start.
    let mut jump = 1;
    let mut target = None;
    loop {
        let mut state = shared.lock();
        while !state.done && state.jump == jump && (state.ready.len() >= AHEAD || state.ended) {
            state = shared.wait(state);
        }
        if state.done {
            return;
        }
        let (wanted, now, playing) = (state.jump, state.now(), state.playing && !state.waiting);
        let newest = state.ready.back().map(|frame| frame.picture.at);
        drop(state);
        if wanted != jump {
            jump = wanted;
            target = Some(now);
            pictures.seek(now);
        } else if playing && newest.is_some_and(|at| at < now - TOO_LATE) {
            pictures.catch_up(now);
        }
        let mut next = pictures.next();
        // From where decoding can start until the wanted time, nothing is shown.
        while let (Some(to), Some(picture)) = (target, &next) {
            if picture.at >= to - 0.001 || shared.lock().done {
                break;
            }
            match pictures.next() {
                Some(later) if later.at > to + 0.001 => {
                    // The one before lasts until after the wanted time.
                    let mut state = shared.lock();
                    if state.jump == jump {
                        state.ready.extend(next.take().map(Frame::new));
                    } else {
                        // While someone looks for a place, there is something to see on the way.
                        state.current = next.take().map(Frame::new);
                    }
                    next = Some(later);
                    break;
                }
                None => break,
                later => next = later,
            }
        }
        target = None;
        let mut state = shared.lock();
        if state.jump == jump {
            match next {
                Some(picture) => state.ready.push_back(Frame::new(picture)),
                None => {
                    state.ended = true;
                    state.problem = pictures.problem.take();
                }
            }
            shared.changed.notify_all();
        }
    }
}

/// Draws the next picture while the editor still shows the one before.
fn draw_ahead(shared: &Shared, turns: usize) {
    let mut last: Option<(Arc<Frame>, (u32, u32))> = None;
    let mut state = shared.lock();
    while !state.done {
        let size = state.size;
        let next = state.ready.front().filter(|_| state.playing && size.0 > 0).cloned();
        let is_new = |next: &Arc<Frame>| {
            last.as_ref().is_none_or(|(frame, before)| !Arc::ptr_eq(frame, next) || *before != size)
        };
        match next.filter(is_new) {
            Some(frame) => {
                drop(state);
                frame.draw_ahead(turns, size);
                last = Some((frame, size));
                state = shared.lock();
            }
            None => state = shared.wait(state),
        }
    }
}

fn make_sound(shared: &Shared, mut sound: Sound) {
    let mut speaker: Option<(Speaker, u32)> = None;
    let mut jump = 0;
    loop {
        let mut state = shared.lock();
        while !state.done && (!state.playing || state.waiting) {
            // What was not heard yet is left out, so that a pause is at once, and comes again afterwards.
            speaker = None;
            jump = 0;
            state = shared.wait(state);
        }
        if state.done {
            return;
        }
        let (wanted, now, volume) = (state.jump, state.now(), state.volume);
        drop(state);
        if jump != wanted {
            jump = wanted;
            speaker = None;
            sound.seek(now);
        }
        let Some(mut piece) = sound.next() else {
            // The clock goes on by itself.
            let state = shared.lock();
            if state.playing && state.jump == jump && !state.done {
                drop(shared.wait(state));
            }
            continue;
        };
        let rate = sound.rate.max(1);
        if speaker.as_ref().is_none_or(|(_, before)| *before != rate) {
            speaker = Speaker::open(rate).map(|speaker| (speaker, rate));
            // The first piece starts a little earlier, and opening took a moment.
            let now = shared.lock().now();
            let early = ((now - piece.at) * rate as f64).max(0.) as usize * 2;
            piece.samples.drain(..early.min(piece.samples.len()));
            piece.at = piece.at.max(now);
        }
        let Some((out, _)) = &mut speaker else {
            // Without a speaker, there is nothing to do until something changes.
            let state = shared.lock();
            if state.playing && state.jump == jump && !state.done {
                drop(shared.wait(state));
            }
            continue;
        };
        piece.samples.iter_mut().for_each(|sample| *sample *= volume * volume);
        let end = piece.at + piece.samples.len() as f64 / 2. / rate as f64;
        if !out.write(&piece.samples) {
            speaker = None;
            continue;
        }
        let heard = end - out.waiting() as f64 / rate as f64;
        let mut state = shared.lock();
        if state.playing && state.jump == jump && !state.waiting {
            state.follow(heard);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_wait_for_late_sound() {
        let mut state = State { playing: true, ..State::default() };
        state.set_clock(1.);
        state.follow(0.7);
        let at = state.now();
        assert!((1. ..1.1).contains(&at), "{at}");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(state.now(), at, "it waits");
        std::thread::sleep(Duration::from_millis(400));
        assert!(state.now() > at + 0.1, "it goes on");
        state.follow(5.);
        assert!(state.now() >= 5.);
    }
}
