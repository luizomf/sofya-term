//! A candle over dark water, drawn in characters. It burns until a key.
//!
//! Every point of the picture is lit, 48 to a cell, and then each cell gets the character and the two colors that lose the
//! least of its points. Everything that moves comes back to where it began after `LOOP` seconds, so each frame is drawn once: a
//! candle that burns for hours costs what the terminal takes to show it.

#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::imprecise_flops,
    clippy::suboptimal_flops,
    reason = "a picture is made of small numbers, and its formulas are to be read"
)]

use std::{
    array,
    f32::consts::TAU,
    io,
    ops::{Add, Mul},
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant, SystemTime},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
};
use sofya_kernel::{Signal, Signals, began};
use sofya_panes::List;
use sofya_wire::{Cell, Frame};

use super::{
    LOST,
    draw::{Depth, Painter},
    input::{Answer, Input},
    terminal::Terminal,
};

/// What's left of it is a stub by then, still lit.
const WEEK: Duration = Duration::from_hours(7 * 24);
/// Between two frames, and how many there are until the first one again.
const PACE: Duration = Duration::from_millis(50);
const FRAMES: usize = 120;

/// Burns until a key, or until somebody ends this program, and says how the terminal did.
pub fn light() -> io::Result<String> {
    let mut signals = Signals::hear()?;
    let (mut terminal, typed) = Terminal::new(b"")?;
    let mut tally = Tally::default();
    let done = if typed.iter().any(is_key) { Ok(()) } else { burn(&mut terminal, &mut signals, &mut tally) };
    drop(terminal);
    done.map(|()| format!("{} frames, the slowest in {:.1} ms", tally.frames, tally.slowest.as_secs_f32() * 1000.0))
}

/// From 0 to 1, how much is gone: as long as the oldest shell awake has been there.
fn burnt() -> f32 {
    let age = |list: &List, pane: u32| SystemTime::now().duration_since(began(list.process(pane).ok()??)?).ok();
    let list = List::open().ok();
    let ages = list
        .iter()
        .flat_map(|list| list.read().unwrap_or_default().into_iter().filter_map(|pane| age(list, pane.number)));
    ages.max().unwrap_or_default().div_duration_f32(WEEK).min(1.0)
}

/// How the terminal does with it, as a small bench.
#[derive(Default)]
struct Tally {
    frames: usize,
    /// From when we had one until the terminal took all of it, and drew it if it says so.
    slowest: Duration,
}

impl Tally {
    fn note(&mut self, sent: &mut Option<Instant>) {
        if let Some(sent) = sent.take() {
            self.frames += 1;
            self.slowest = self.slowest.max(sent.elapsed());
        }
    }
}

const fn is_key(input: &Input) -> bool {
    matches!(input, Input::Key(..) | Input::Text(_) | Input::Paste(_))
}

fn burn(terminal: &mut Terminal, signals: &mut Signals, tally: &mut Tally) -> io::Result<()> {
    let mut painter = Painter::new(terminal.abilities, terminal.colors.clone());
    let size = |terminal: &Terminal| [terminal.size().cols, terminal.size().rows];
    let mut film = Film::new(size(terminal), burnt(), painter.abilities.depth);
    let (lit, mut due, mut sent) = (Instant::now(), Instant::now(), None);
    loop {
        // One that takes nothing any more, as over a link that is gone, isn't owed more frames: they would all wait here.
        if sent.is_none() && terminal.is_ready() && Instant::now() >= due {
            due = Instant::now() + PACE;
            film.resize(size(terminal));
            let mut frame = film.frame((lit.elapsed().as_millis() / PACE.as_millis()) as usize % FRAMES);
            frame.background = painter.colors.background;
            terminal.write(&painter.paint(&frame, None, None));
            if terminal.answers {
                terminal.write(b"\x1b[5n");
            }
            sent = Some(Instant::now());
        }
        if terminal.flush().is_err() {
            return Ok(()); // it's gone
        }
        if !terminal.answers && terminal.is_ready() {
            tally.note(&mut sent);
        }
        let next = match sent {
            Some(sent) => sent + LOST,
            None if terminal.is_ready() => due,
            None => Instant::now() + LOST, // `poll` says when it has room
        };
        let [comes, signaled] = wait(terminal, signals, next)?;
        if signaled {
            for signal in signals.take()? {
                match signal {
                    Signal::Resized => {}
                    Signal::Continued => {
                        terminal.begin_again()?;
                        painter.forget();
                        (due, sent) = (Instant::now(), None);
                    }
                    Signal::End(_) => return Ok(()),
                }
            }
        }
        let mut came = terminal.parser.expire(Instant::now());
        if comes {
            let Ok(more) = terminal.read() else { return Ok(()) };
            came.extend(more);
        }
        if came.iter().any(is_key) {
            return Ok(());
        }
        if came.contains(&Input::Answer(Answer::Here)) {
            tally.note(&mut sent);
        }
        sent = sent.filter(|sent| sent.elapsed() < LOST);
    }
}

/// Until the terminal says something or has room for more, a signal comes, or it's time.
fn wait(terminal: &Terminal, signals: &Signals, due: Instant) -> io::Result<[bool; 2]> {
    let flags = if terminal.is_ready() { PollFlags::IN } else { PollFlags::IN | PollFlags::OUT };
    let mut waiting = [PollFd::new(terminal, flags), PollFd::new(signals, PollFlags::IN)];
    let due = terminal.parser.due().map_or(due, |other| other.min(due));
    let left = Timespec::try_from(due.saturating_duration_since(Instant::now())).unwrap_or_default();
    match poll(&mut waiting, Some(&left)) {
        Ok(_) | Err(Errno::INTR) => {}
        Err(error) => return Err(error.into()),
    }
    let comes = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
    Ok(waiting.map(|one| one.revents().intersects(comes)))
}

/// All the frames of a size, each from when it's first seen.
struct Film {
    size: [u16; 2],
    burnt: f32,
    shapes: Vec<(char, u64)>,
    frames: Vec<Option<Vec<Dot>>>,
}

impl Film {
    fn new(size: [u16; 2], burnt: f32, depth: Depth) -> Self {
        let mut shapes = shapes();
        // A terminal with fewer colors is an old one, whose font has few of these. The first two are in all.
        shapes.truncate(match depth {
            Depth::Full => shapes.len(),
            Depth::Palette => BLOCKS,
            Depth::Sixteen => 2,
        });
        Self { size, burnt, shapes, frames: vec![None; FRAMES] }
    }

    fn resize(&mut self, size: [u16; 2]) {
        if self.size != size {
            (self.size, self.frames) = (size, vec![None; FRAMES]);
        }
    }

    fn frame(&mut self, number: usize) -> Frame {
        let [cols, rows] = self.size.map(usize::from);
        let dots = self.frames[number].get_or_insert_with(|| {
            draw([cols, rows], &Candle::at(LOOP * number as f32 / FRAMES as f32, self.burnt), &self.shapes)
        });
        let cells = dots.iter().map(|dot| Cell {
            text: (&*dot.shape.encode_utf8(&mut [0; 4])).into(),
            fg: dot.ink,
            bg: Some(dot.paper),
            ..Cell::default()
        });
        Frame { cols: self.size[0], cells: cells.collect(), ..Frame::default() }
    }
}

/// Seconds until the flame and the water are where they began.
const LOOP: f32 = 6.0;
/// Points of light in a cell.
const ACROSS: usize = 4;
const DOWN: usize = 12;
const POINTS: usize = ACROSS * DOWN;
/// From here on, on both sides, there's little to see but the dark, and four points tell all of a cell.
const FAR: f32 = 3.0;

#[derive(Clone, Copy, Default)]
struct Light([f32; 3]);

impl Add for Light {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(array::from_fn(|i| self.0[i] + other.0[i]))
    }
}

impl Mul<f32> for Light {
    type Output = Self;
    fn mul(self, share: f32) -> Self {
        Self(self.0.map(|part| part * share))
    }
}

fn mix(from: Light, to: Light, share: f32) -> Light {
    from * (1.0 - share) + to * share
}

/// 0 before `from`, 1 after `to`, and no corner on the way.
fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let share = ((at - from) / (to - from)).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// Goes round `times` in a loop.
fn wave(times: f32, time: f32, phase: f32) -> f32 {
    (TAU * times * time / LOOP + phase).sin()
}

/// The candle at one moment. It's as wide as 2, from -1 to 1, and the water is at 0.
struct Candle {
    time: f32,
    /// How high the wax is.
    top: f32,
    lean: f32,
    tall: f32,
    glow: f32,
}

impl Candle {
    fn at(time: f32, burnt: f32) -> Self {
        let lean = 0.13 * wave(1.0, time, 0.4) + 0.09 * wave(2.0, time, 2.1) + 0.05 * wave(5.0, time, 1.0);
        let breath = 0.5 * wave(2.0, time, 0.9) + 0.3 * wave(5.0, time, 4.0) + 0.2 * wave(9.0, time, 2.2);
        Self { time, top: 1.95 - 1.45 * burnt, lean, tall: 2.35 + 0.11 * breath, glow: 1.0 + 0.07 * breath }
    }

    fn flame(&self, x: f32, y: f32) -> Light {
        const FOOT: f32 = 0.2;
        let up = (y - self.top - FOOT) / self.tall;
        if !(-0.03..1.0).contains(&up) {
            return Light::default();
        }
        let up = up.max(0.0);
        let shiver = 0.035 * wave(7.0, self.time, -5.0 * up) * up;
        let across = x - self.lean * up.powf(1.6) - shiver;
        // A drop: as wide as 1 where it's widest, and a point at the tip.
        let wide = 0.66 * (up / 0.27).powf(0.55) * ((1.0 - up) / 0.73).powf(1.12);
        let out = across.abs() / wide.max(0.001);
        let body = 1.0 - smooth(0.72, 1.06, out);
        let core = 1.0 - smooth(0.0, 0.8, (out * out + ((up - 0.27) / 0.36).powi(2)).sqrt());
        let mantle = mix(Light([2.3, 0.50, 0.035]), Light([1.9, 0.33, 0.02]), smooth(0.35, 1.0, up));
        let heart = Light([5.2, 3.5, 1.5]);
        // Next to the wick it's thin, and blue at the edge.
        let thin = smooth(0.0, 0.2, up);
        let blue = Light([0.02, 0.07, 0.30]) * ((1.0 - smooth(0.0, 0.16, up)) * body);
        mix(mantle, heart, core) * (body * (0.10 + 0.90 * thin) * self.glow) + blue
    }

    /// The light of the wax and of the wick, and how much of what's behind they hide.
    fn wax(&self, x: f32, y: f32) -> (Light, f32) {
        let below = self.top - y;
        let bend = 0.10 * smooth(0.0, 0.7, -below);
        if (-0.62..0.12).contains(&below) && (x - bend).abs() < 0.055 {
            let ember = smooth(0.42, 0.6, -below);
            return (mix(Light([0.05, 0.025, 0.012]), Light([3.0, 0.7, 0.1]), ember), 1.0);
        }
        // Seen from a little above, the top is an ellipse, and the rim isn't quite even.
        let rim = 0.17 * (1.0 - x * x).max(0.0).sqrt();
        let uneven = 0.05 * (3.0 * x + 0.6).sin() + 0.03 * (7.0 * x).sin();
        let ivory = Light([1.0, 0.74, 0.42]);
        let mut hides = 1.0 - smooth(0.985, 1.0, x.abs());
        let mut lit = if below < -rim - uneven {
            hides = 0.0;
            Light::default()
        } else if below < rim - uneven {
            // The pool of melted wax, brightest around the wick.
            let edge = smooth(0.62, 1.0, (x * x + (below / rim.max(0.01)).powi(2) * (1.0 - x * x)).sqrt());
            ivory * ((1.25 - 0.62 * x.abs() - 0.35 * edge) * self.glow)
        } else {
            // Wax lets light in, so it glows from the top down.
            let deep = below - rim + uneven;
            let round = (1.0 - x * x).max(0.0).sqrt();
            let inside = 0.95 * (-0.85 * deep).exp() + 0.05 + 0.35 * (-22.0 * deep).exp();
            let grain = 1.0 + 0.03 * (23.0 * x + 2.0 * (1.7 * y).sin()).sin();
            let warm = mix(ivory, Light([1.0, 0.45, 0.16]), smooth(0.0, 2.2, deep));
            warm * (inside * (0.35 + 0.65 * round) * grain * self.glow)
        };
        // One drip, on the right, that ran over the rim and set: a thread with a drop at its end.
        let long = (1.02f32).min(self.top - 0.25);
        let thread = 0.105 + 0.075 * smooth(0.35 * long, long, below) + 0.12 * (1.0 - smooth(0.0, 0.28, below));
        let (side, ends) = ((x - 0.66) / thread, ((below - long) / 0.19).max(0.0));
        let away = (side * side + ends * ends).sqrt();
        if away < 1.0 && below > rim - uneven - 0.02 {
            let round = (1.0 - away * away).sqrt();
            let shine = (1.0 - ((side + 0.35).powi(2) + 0.2 * ends * ends)).max(0.0);
            let drip =
                ivory * ((0.30 + 0.62 * (-0.75 * below).exp()) * (0.45 + 0.4 * round + 0.35 * shine) * self.glow);
            lit = mix(lit, drip, 1.0 - smooth(0.9, 1.0, away));
            hides = f32::max(hides, 1.0 - smooth(0.9, 1.0, away));
        }
        (lit, hides)
    }

    /// The candle, and `behind` where it's not.
    fn over(&self, x: f32, y: f32, behind: Light) -> Light {
        if x.abs() > 1.2 {
            return behind; // neither the flame nor the drip gets there
        }
        let (wax, hides) = self.wax(x, y);
        let flame = self.flame(x, y);
        // The wick stands in the flame, which is thin there.
        let front = if y > self.top + 0.12 && hides > 0.5 { 0.4 } else { 1.0 };
        let share = (flame.0[0] / 2.2).min(1.0);
        mix(behind, wax, hides) * (1.0 - 0.75 * share * front) + flame * front
    }

    /// The air around the flame, which shines a little too.
    fn air(&self, x: f32, y: f32) -> Light {
        let up = y - self.top - 0.9;
        let up = if up > 0.0 { 1.2 * up } else { 0.8 * up };
        let far = (x * x + up * up).sqrt();
        // It ends before the picture does, so that there's no edge where the terminal's own dark begins.
        let ends = 1.0 - smooth(0.6, 3.8, far);
        Light([1.0, 0.42, 0.12]) * (self.glow * ends * (0.17 * (-0.95 * far).exp() + 0.035 * (-0.3 * far).exp()))
    }

    /// How the water leans at a place: along x and towards whoever looks.
    fn ripple(&self, x: f32, z: f32) -> [f32; 2] {
        // Which way each goes and how fast, how often it turns in a loop, how high it is.
        const WAVES: [[f32; 5]; 8] = [
            [0.35, 1.7, 2.0, 0.0, 0.017],
            [-0.75, 2.6, 3.0, 1.3, 0.018],
            [1.3, 3.9, 4.0, 2.6, 0.020],
            [-1.9, 5.3, 5.0, 0.7, 0.020],
            [2.7, 7.1, 6.0, 4.4, 0.018],
            [-3.6, 9.7, 7.0, 5.2, 0.015],
            [4.6, 12.3, 8.0, 3.1, 0.011],
            [-1.7, 15.1, 9.0, 1.9, 0.008],
        ];
        let mut lean = [0.0; 2];
        for [along, away, times, phase, high] in WAVES {
            let slope = high * (along * x + away * z - TAU * times * self.time / LOOP + phase).cos();
            let long = (along * along + away * away).sqrt();
            lean[0] += slope * along / long;
            lean[1] += slope * away / long;
        }
        // And rings that go out from the candle.
        let far = (x * x + z * z).sqrt().max(0.3);
        let ring = 0.020 * (-0.25 * far).exp() * (4.2 * far - TAU * 4.0 * self.time / LOOP).cos();
        [lean[0] + ring * x / far, lean[1] + ring * z / far]
    }
}

/// From where it's seen: how high, how far away, and where the middle of the picture is.
const EYE: [f32; 2] = [2.6, 15.0];
const MIDDLE: f32 = -0.05;

/// Of a place in the picture, in the units of the candle as it stands there.
fn see(candle: &Candle, x: f32, y: f32) -> Light {
    // The foot of the candle is round, so in its middle the water begins lower.
    let foot = -0.17 * (1.0 - x * x).max(0.0).sqrt();
    let water = water(candle, x, y);
    let seen = if y > 0.0 || (x.abs() < 1.0 && y > foot) { candle.over(x, y.max(0.0), water) } else { water };
    // And the water goes dark before the picture ends.
    (seen + candle.air(x, y)) * smooth(-6.0, -4.6, y)
}

/// Between the ripples that are drawn there are smaller ones, and they soften what the water shows.
const SMALLER: [[f32; 2]; 5] = [[0.0, 0.0], [0.012, 0.020], [-0.014, 0.012], [0.009, -0.021], [-0.008, -0.013]];

fn water(candle: &Candle, x: f32, y: f32) -> Light {
    let [high, away] = EYE;
    let slope = [x / away, (y - high) / away];
    if slope[1] > -0.004 {
        return Light::default(); // the sky
    }
    let far = -high / slope[1];
    let (over, near) = (slope[0] * far, far - away); // from the candle: across, and behind it
    let ripple = candle.ripple(over, near);
    SMALLER
        .iter()
        .map(|by| mirror(candle, slope, [over, near], [ripple[0] + by[0], ripple[1] + by[1]]) * (1.0 / 5.0))
        .fold(Light::default(), Light::add)
}

/// What water that leans so shows there.
fn mirror(candle: &Candle, slope: [f32; 2], [over, near]: [f32; 2], [lean_x, lean_z]: [f32; 2]) -> Light {
    // The way of the eye, turned back by water that leans so.
    let long = (slope[0] * slope[0] + slope[1] * slope[1] + 1.0).sqrt();
    let way = [slope[0] / long, slope[1] / long, 1.0 / long];
    let level = (lean_x * lean_x + lean_z * lean_z + 1.0).sqrt();
    let normal = [-lean_x / level, 1.0 / level, -lean_z / level];
    let into = way[0] * normal[0] + way[1] * normal[1] + way[2] * normal[2];
    let back: [f32; 3] = array::from_fn(|i| way[i] - 2.0 * into * normal[i]);
    let mirrors = 0.20 + 0.80 * (1.0 - into.abs()).powi(4);
    let mut light = Light::default();
    if near < 0.0 && back[2] > 0.001 {
        let there = -near / back[2];
        let [at_x, at_y] = [over + back[0] * there, back[1] * there];
        if at_y > 0.0 {
            light = (candle.over(at_x, at_y, Light::default()) + candle.air(at_x, at_y) * 0.6) * mirrors;
        }
    }
    // And the flame lights each ripple that turns to it.
    let flame = [-over, candle.top + 1.0, -near];
    let distance = (flame[0] * flame[0] + flame[1] * flame[1] + flame[2] * flame[2]).sqrt();
    let faces = (flame[0] * normal[0] + flame[1] * normal[1] + flame[2] * normal[2]) / distance;
    let half: [f32; 3] = array::from_fn(|i| flame[i] / distance - way[i]);
    let half_long = (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt();
    let shine = ((half[0] * normal[0] + half[1] * normal[1] + half[2] * normal[2]) / half_long).max(0.0);
    let fall = candle.glow / (1.0 + 0.08 * distance * distance);
    light
        + Light([0.12, 0.050, 0.018]) * (faces.max(0.0) * fall * 0.5)
        + Light([1.0, 0.42, 0.11]) * (fall * (1.3 * shine.powi(300) + 0.30 * shine.powi(60)))
}

/// As a film has it: bright things lose their colour slowly and never burn. Then as a screen wants it, up to 255.
fn develop(light: Light) -> [f32; 3] {
    light.0.map(|part| {
        let x = part.max(0.0) * 0.8;
        ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0
    })
}

/// How many of them are blocks, which almost any font has.
const BLOCKS: usize = 11;

/// The characters there are to choose from, and which points of a cell each one covers.
fn shapes() -> Vec<(char, u64)> {
    let cover = |covers: &dyn Fn(usize, usize) -> bool| {
        (0..POINTS).filter(|at| covers(at % ACROSS, at / ACROSS)).fold(0, |mask, at| mask | 1u64 << at)
    };
    let mut shapes = vec![
        ('▄', cover(&|_, y| y >= 6)),
        ('▌', cover(&|x, _| x < 2)),
        ('▂', cover(&|_, y| y >= 9)),
        ('▆', cover(&|_, y| y >= 3)),
        ('▎', cover(&|x, _| x < 1)),
        ('▊', cover(&|x, _| x < 3)),
        ('▘', cover(&|x, y| x < 2 && y < 6)),
        ('▝', cover(&|x, y| x >= 2 && y < 6)),
        ('▖', cover(&|x, y| x < 2 && y >= 6)),
        ('▗', cover(&|x, y| x >= 2 && y >= 6)),
        ('▚', cover(&|x, y| (x < 2) == (y < 6))),
    ];
    // The sextants, two by three. The four that are missing among them are the empty cell, the halves and the full one.
    let mut code = 0x1fb00;
    for bits in 1..63usize {
        if bits != 0b01_01_01 && bits != 0b10_10_10 {
            shapes.push((char::from_u32(code).unwrap_or(' '), cover(&|x, y| bits >> (y / 4 * 2 + x / 2) & 1 == 1)));
            code += 1;
        }
    }
    shapes
}

/// What's in a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dot {
    shape: char,
    ink: [u8; 3],
    paper: [u8; 3],
}

/// The shape and the two colors that are nearest to these points.
fn fit(points: &[[f32; 3]; POINTS], grain: f32, shapes: &[(char, u64)]) -> Dot {
    // `grain`, from 0 to 1, is what hides the steps between two colors that are nearly the same.
    let bytes = |sum: [f32; 3], count: f32| sum.map(|part| (part / count + grain).clamp(0.0, 255.0) as u8);
    let weigh = |sum: [f32; 3], count: f32| sum.iter().map(|part| part * part).sum::<f32>() / count;
    let all: [f32; 3] = array::from_fn(|i| points.iter().map(|point| point[i]).sum());
    let count = POINTS as f32;
    let mut best = Dot { shape: ' ', ink: [0; 3], paper: bytes(all, count) };
    let mut kept = weigh(all, count) + 60.0; // a shape has to be worth it
    let most: f32 = points.iter().flatten().map(|part| part * part).sum();
    if most <= kept {
        return best; // in the dark all of them are nearly the same
    }
    for &(shape, mask) in shapes {
        let mut sum = [0.0; 3];
        let mut left = mask;
        while left != 0 {
            let point = &points[left.trailing_zeros() as usize];
            (0..3).for_each(|i| sum[i] += point[i]);
            left &= left - 1;
        }
        let inside = mask.count_ones() as f32;
        let rest: [f32; 3] = array::from_fn(|i| all[i] - sum[i]);
        let keeps = weigh(sum, inside) + weigh(rest, count - inside);
        if keeps > kept {
            kept = keeps;
            best = Dot { shape, ink: bytes(sum, inside), paper: bytes(rest, count - inside) };
        }
    }
    best
}

/// Even enough that no two cells side by side get the same, and always the same for a cell.
fn grain(col: usize, row: usize) -> f32 {
    (52.982_918 * (0.067_110_56 * col as f32 + 0.005_837_15 * row as f32).fract()).fract()
}

fn draw([cols, rows]: [usize; 2], candle: &Candle, shapes: &[(char, u64)]) -> Vec<Dot> {
    let mut dots = vec![Dot { shape: ' ', ink: [0; 3], paper: [0; 3] }; cols * rows];
    // On any window it's as high as six candles are wide, and a cell is twice as high as it's wide.
    let unit = 12.4 / (rows * DOWN) as f32;
    let lines = Mutex::new(dots.chunks_mut(cols.max(1)).enumerate());
    let next = || lines.lock().unwrap_or_else(PoisonError::into_inner).next();
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, |count| count.get().div_ceil(2).min(4)) {
            scope.spawn(|| {
                while let Some((row, line)) = next() {
                    for (col, dot) in line.iter_mut().enumerate() {
                        // From a corner of the cell, in points.
                        let place = |right: f32, down: f32| {
                            let x = (col * ACROSS) as f32 + right - (cols * ACROSS) as f32 / 2.0;
                            let y = (rows * DOWN) as f32 / 2.0 - (row * DOWN) as f32 - down;
                            [x * unit * 1.5, y * unit + MIDDLE]
                        };
                        let points = if place(2.0, 0.0)[0].abs() < FAR {
                            array::from_fn(|at| {
                                let [x, y] = place((at % ACROSS) as f32 + 0.5, (at / ACROSS) as f32 + 0.5);
                                develop(see(candle, x, y))
                            })
                        } else {
                            let few: [_; 4] = array::from_fn(|at| {
                                let [x, y] = place((at % 2) as f32 * 2.0 + 1.0, (at / 2) as f32 * 6.0 + 3.0);
                                develop(see(candle, x, y))
                            });
                            array::from_fn(|at| few[at % ACROSS / 2 + at / ACROSS / 6 * 2])
                        };
                        *dot = fit(&points, grain(col, row), shapes);
                    }
                }
            });
        }
    });
    dots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_burns_down_and_stays_lit() {
        // The first row with the light of the flame, from the top.
        let tip = |burnt: f32, depth| {
            let frame = Film::new([80, 72], burnt, depth).frame(0);
            let is_lit = |row: &[Cell]| row.iter().any(|cell| cell.bg.is_some_and(|[red, ..]| red > 200));
            frame.rows().position(is_lit).unwrap()
        };
        for depth in [Depth::Full, Depth::Palette, Depth::Sixteen] {
            let [whole, half, stub] = [0.0, 0.5, 1.0].map(|burnt| tip(burnt, depth));
            assert!(whole < half && half < stub && stub < 36, "{whole}, {half}, {stub}");
        }
    }

    #[test]
    fn each_shape_is_there_once() {
        let mut shapes = shapes();
        assert!(shapes[..BLOCKS].iter().all(|(shape, _)| ('▀'..='▟').contains(shape)));
        assert_eq!(shapes.last().map(|(shape, _)| *shape), Some('\u{1fb3b}'));
        shapes.sort_unstable_by_key(|(_, points)| *points);
        assert!(shapes.windows(2).all(|two| two[0].1 != two[1].1));
    }

    #[test]
    fn any_size_will_do() {
        for size in [[1, 1], [3, 200], [200, 2]] {
            let mut film = Film::new([80, 24], 0.0, Depth::Full);
            film.resize(size);
            assert_eq!(film.frame(FRAMES - 1).cells.len(), usize::from(size[0]) * usize::from(size[1]));
        }
    }
}
