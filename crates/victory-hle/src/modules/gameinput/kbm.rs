//! `VICTORY_KBM=1`: keyboard and mouse as on a PC, through the stand-in pad.
//! The title is not changed and is not read: it sees one gamepad, as with the
//! plain keyboard table, only the table is a PC one, and the mouse is the
//! right stick (the camera). Its buttons and wheel are pad buttons too.
//!
//! Driving wants W and S on the triggers, walking on the left stick, and
//! nothing here knows which the title is in: Caps Lock (or the profile's
//! `car_toggle`) switches between the two tables.
//!
//! `VICTORY_KBM_PROFILE=<file>`: a text profile over the defaults below, one
//! `target = input, input` a line, in `[foot]` and `[car]` sections, and the
//! settings `sensitivity` (camera speed, 1 = default), `invert_y` (0 or 1),
//! `car_toggle` (a key), `car_at_start` (0 or 1). Targets: A B X Y LB RB LT RT
//! LS RS (stick clicks) UP DOWN LEFT RIGHT (D-pad) MENU VIEW, and LS_UP
//! LS_DOWN LS_LEFT LS_RIGHT RS_UP RS_DOWN RS_LEFT RS_RIGHT. Inputs: letters,
//! digits, F2-F12, Space Enter Esc Tab Back Shift Ctrl Alt CapsLock Up Down
//! Left Right Insert Delete Home End PageUp PageDown, Mouse1-Mouse5, WheelUp,
//! WheelDown.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

/// Whether the PC table is on.
pub(super) fn on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("VICTORY_KBM").is_some_and(|v| v == "1"));
    *ON
}

/// Mouse motion since the last pad, from the captured pointer.
static MOTION: [AtomicI64; 2] = [AtomicI64::new(0), AtomicI64::new(0)];

/// The pointer moved `(dx, dy)` (screen pixels, y down).
pub(super) fn moved(dx: i64, dy: i64) {
    MOTION[0].fetch_add(dx, Ordering::Relaxed);
    MOTION[1].fetch_add(dy, Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Button(u32),
    LeftTrigger,
    RightTrigger,
    /// Stick (0 left, 1 right), axis (0 x, 1 y), direction.
    Stick(usize, usize, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Input {
    Key(u8),
    WheelUp,
    WheelDown,
}

#[derive(Clone, Debug)]
struct Profile {
    foot: Vec<(Target, Vec<Input>)>,
    car: Vec<(Target, Vec<Input>)>,
    sensitivity: f32,
    invert_y: bool,
    car_toggle: u8,
    car_at_start: bool,
}

const VK_SHIFT: u8 = 0xA0;
const VK_RSHIFT: u8 = 0xA1;
const VK_CTRL: u8 = 0xA2;
const VK_RCTRL: u8 = 0xA3;
const VK_ALT: u8 = 0xA4;
const VK_CAPS: u8 = 0x14;

fn target(name: &str) -> Option<Target> {
    Some(match name.trim().to_ascii_uppercase().as_str() {
        "A" => Target::Button(A),
        "B" => Target::Button(B),
        "X" => Target::Button(X),
        "Y" => Target::Button(Y),
        "LB" => Target::Button(LEFT_SHOULDER),
        "RB" => Target::Button(RIGHT_SHOULDER),
        "LS" => Target::Button(LEFT_STICK),
        "RS" => Target::Button(RIGHT_STICK),
        "UP" => Target::Button(UP),
        "DOWN" => Target::Button(DOWN),
        "LEFT" => Target::Button(LEFT),
        "RIGHT" => Target::Button(RIGHT),
        "MENU" => Target::Button(MENU),
        "VIEW" => Target::Button(VIEW),
        "LT" => Target::LeftTrigger,
        "RT" => Target::RightTrigger,
        "LS_UP" => Target::Stick(0, 1, 1.0),
        "LS_DOWN" => Target::Stick(0, 1, -1.0),
        "LS_LEFT" => Target::Stick(0, 0, -1.0),
        "LS_RIGHT" => Target::Stick(0, 0, 1.0),
        "RS_UP" => Target::Stick(1, 1, 1.0),
        "RS_DOWN" => Target::Stick(1, 1, -1.0),
        "RS_LEFT" => Target::Stick(1, 0, -1.0),
        "RS_RIGHT" => Target::Stick(1, 0, 1.0),
        _ => return None,
    })
}

fn input(name: &str) -> Option<Input> {
    let n = name.trim();
    let key = |vk: u8| Some(Input::Key(vk));
    match n.to_ascii_lowercase().as_str() {
        "wheelup" => return Some(Input::WheelUp),
        "wheeldown" => return Some(Input::WheelDown),
        "mouse1" | "mouseleft" => return key(0x01),
        "mouse2" | "mouseright" => return key(0x02),
        "mouse3" | "mousemiddle" => return key(0x04),
        "mouse4" => return key(0x05),
        "mouse5" => return key(0x06),
        "space" => return key(0x20),
        "enter" => return key(0x0D),
        "esc" | "escape" => return key(0x1B),
        "tab" => return key(0x09),
        "back" | "backspace" => return key(0x08),
        "shift" | "lshift" => return key(VK_SHIFT),
        "rshift" => return key(VK_RSHIFT),
        "ctrl" | "lctrl" => return key(VK_CTRL),
        "rctrl" => return key(VK_RCTRL),
        "alt" | "lalt" => return key(VK_ALT),
        "capslock" | "caps" => return key(VK_CAPS),
        "up" => return key(0x26),
        "down" => return key(0x28),
        "left" => return key(0x25),
        "right" => return key(0x27),
        "insert" => return key(0x2D),
        "delete" => return key(0x2E),
        "home" => return key(0x24),
        "end" => return key(0x23),
        "pageup" => return key(0x21),
        "pagedown" => return key(0x22),
        _ => {}
    }
    // F1 is the settings menu and F3 the stats panel: not offered.
    if let Some(f) = n.strip_prefix(['F', 'f']).and_then(|d| d.parse::<u8>().ok())
        && (2..=12).contains(&f)
        && f != 3
    {
        return key(0x6F + f);
    }
    (n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric()).then(|| Input::Key(n.as_bytes()[0].to_ascii_uppercase()))
}

fn table(lines: &[(&str, &str)]) -> Vec<(Target, Vec<Input>)> {
    lines
        .iter()
        .filter_map(|(t, i)| Some((target(t)?, i.split(',').filter_map(input).collect())))
        .collect()
}

impl Profile {
    /// GTA-on-PC-like defaults, onto the console pad's buttons.
    fn defaults() -> Profile {
        let foot = table(&[
            ("LS_UP", "W"),
            ("LS_DOWN", "S"),
            ("LS_LEFT", "A"),
            ("LS_RIGHT", "D"),
            ("A", "Shift, Enter"),    // sprint; confirm in menus
            ("X", "Space"),           // jump
            ("Y", "F"),               // enter or leave a vehicle
            ("B", "R, Back"),         // reload; back in menus
            ("LB", "Tab"),            // weapon wheel
            ("RB", "Q"),              // cover
            ("LT", "Mouse2"),         // aim
            ("RT", "Mouse1"),         // fire
            ("LS", "Ctrl"),           // crouch / stealth
            ("RS", "C, Mouse3"),      // look back
            ("UP", "Up, T"),          // phone
            ("DOWN", "Down"),
            ("LEFT", "Left, WheelDown"),
            ("RIGHT", "Right, E, WheelUp"),
            ("MENU", "Esc, P, M"),
            ("VIEW", "V"),            // camera
        ]);
        let car = table(&[
            ("LS_LEFT", "A"),
            ("LS_RIGHT", "D"),
            ("LS_UP", "Ctrl"),        // lean forward
            ("LS_DOWN", "Shift"),     // lean back
            ("RT", "W"),              // throttle
            ("LT", "S"),              // brake / reverse
            ("RB", "Space"),          // handbrake
            ("Y", "F"),               // leave the vehicle
            ("A", "Enter"),
            ("B", "R, Back"),
            ("LB", "Tab"),
            ("LS", "H, Q"),           // horn
            ("RS", "C, Mouse3"),
            ("UP", "Up, T"),
            ("DOWN", "Down"),
            ("LEFT", "Left, WheelDown"),
            ("RIGHT", "Right, E, WheelUp"),
            ("MENU", "Esc, P, M"),
            ("VIEW", "V"),
        ]);
        Profile { foot, car, sensitivity: 1.0, invert_y: false, car_toggle: VK_CAPS, car_at_start: false }
    }

    /// The defaults with `text` over them: a line names a target's inputs,
    /// which replace the default ones of that table.
    fn parse(text: &str) -> Profile {
        let mut p = Profile::defaults();
        let mut car = false;
        for line in text.lines() {
            let line = line.split(['#', ';']).next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            match line.to_ascii_lowercase().as_str() {
                "[foot]" => {
                    car = false;
                    continue;
                }
                "[car]" => {
                    car = true;
                    continue;
                }
                _ => {}
            }
            let Some((key, value)) = line.split_once('=') else {
                tracing::warn!(line, "keyboard and mouse profile: not `target = inputs`");
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key.to_ascii_lowercase().as_str() {
                "sensitivity" => p.sensitivity = value.parse::<f32>().unwrap_or(1.0).clamp(0.05, 10.0),
                "invert_y" => p.invert_y = value == "1",
                "car_at_start" => p.car_at_start = value == "1",
                "car_toggle" => {
                    if let Some(Input::Key(vk)) = input(value) {
                        p.car_toggle = vk;
                    }
                }
                _ => match target(key) {
                    Some(t) => {
                        let inputs: Vec<Input> = value.split(',').filter_map(input).collect();
                        let table = if car { &mut p.car } else { &mut p.foot };
                        table.retain(|(old, _)| *old != t);
                        table.push((t, inputs));
                    }
                    None => tracing::warn!(key, "keyboard and mouse profile: no such target"),
                },
            }
        }
        p
    }

    fn load() -> Profile {
        match std::env::var_os("VICTORY_KBM_PROFILE") {
            Some(path) => match std::fs::read_to_string(&path) {
                Ok(text) => Profile::parse(&text),
                Err(error) => {
                    tracing::warn!(path = %std::path::Path::new(&path).display(), %error, "keyboard and mouse profile not read: defaults");
                    Profile::defaults()
                }
            },
            None => Profile::defaults(),
        }
    }
}

/// The wheel's detents as pad presses: each one held long enough for a title
/// that reads its pad once a frame at 15 fps, then let go as long.
const PULSE: Duration = Duration::from_millis(90);

/// Pixels a second of pointer motion that put the stick all the way over, at
/// sensitivity 1.
const FULL: f32 = 2400.0;
/// What the stick shows for the slowest motion: the title's own dead zone
/// would swallow less, and a slow turn would not turn.
const LEAST: f32 = 0.18;
/// How quickly the stick follows the mouse (seconds).
const SMOOTH: f32 = 0.035;

struct State {
    profile: Profile,
    car: bool,
    toggle_held: bool,
    last: Instant,
    stick: (f32, f32),
    /// Wheel detents still to press (up positive), and the current press.
    wheel: i32,
    pulse: Option<(Input, Instant)>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    let profile = Profile::load();
    tracing::info!(
        sensitivity = profile.sensitivity,
        invert_y = profile.invert_y,
        car_at_start = profile.car_at_start,
        "keyboard and mouse as on PC (VICTORY_KBM): the mouse is the camera, Caps Lock switches walking and driving"
    );
    Mutex::new(State {
        car: profile.car_at_start,
        profile,
        toggle_held: false,
        last: Instant::now(),
        stick: (0.0, 0.0),
        wheel: 0,
        pulse: None,
    })
});

/// The stand-in pad from `keys` (mouse buttons among them), the mouse's
/// motion since the last call and `wheel` (detents, up positive).
pub(super) fn pad(keys: &[KeyState], wheel: i32) -> PadState {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let dt = now.duration_since(s.last).as_secs_f32().clamp(0.001, 0.25);
    s.last = now;
    let held = |vk: u8| keys.iter().any(|k| k.virtual_key == vk);
    // Walking or driving.
    let toggle = held(s.profile.car_toggle);
    if toggle && !s.toggle_held {
        s.car = !s.car;
        tracing::info!("keyboard and mouse: {}", if s.car { "driving (W/S on the triggers)" } else { "walking" });
    }
    s.toggle_held = toggle;
    // The wheel's detents, one press each.
    s.wheel = (s.wheel + wheel).clamp(-8, 8);
    if let Some((_, since)) = s.pulse
        && now.duration_since(since) >= PULSE * 2
    {
        s.pulse = None;
    }
    if s.pulse.is_none() && s.wheel != 0 {
        let up = s.wheel > 0;
        s.wheel -= if up { 1 } else { -1 };
        s.pulse = Some((if up { Input::WheelUp } else { Input::WheelDown }, now));
    }
    let pressing = s.pulse.filter(|(_, since)| now.duration_since(*since) < PULSE).map(|(i, _)| i);
    let on = |i: &Input| match i {
        Input::Key(vk) => held(*vk),
        wheel => pressing == Some(*wheel),
    };
    let mut pad = PadState::default();
    let mut sticks = [[0.0f32; 2]; 2];
    let table = if s.car { &s.profile.car } else { &s.profile.foot };
    for (target, inputs) in table {
        if !inputs.iter().any(on) {
            continue;
        }
        match *target {
            Target::Button(bit) => pad.buttons |= bit,
            Target::LeftTrigger => pad.left_trigger = 1.0,
            Target::RightTrigger => pad.right_trigger = 1.0,
            Target::Stick(stick, axis, dir) => sticks[stick][axis] += dir,
        }
    }
    // The mouse: its speed is the right stick's push.
    let (dx, dy) = (MOTION[0].swap(0, Ordering::Relaxed), MOTION[1].swap(0, Ordering::Relaxed));
    let invert = if s.profile.invert_y { -1.0 } else { 1.0 };
    let full = FULL / s.profile.sensitivity;
    let push = |pixels: i64| {
        let speed = pixels as f32 / dt / full;
        if pixels == 0 { 0.0 } else { (speed.abs() * (1.0 - LEAST) + LEAST).min(1.0).copysign(speed) }
    };
    let want = (push(dx), -push(dy) * invert);
    let k = (dt / SMOOTH).min(1.0);
    s.stick = (s.stick.0 + (want.0 - s.stick.0) * k, s.stick.1 + (want.1 - s.stick.1) * k);
    if want == (0.0, 0.0) && s.stick.0.abs() < 0.05 && s.stick.1.abs() < 0.05 {
        s.stick = (0.0, 0.0);
    }
    let clamp = |v: f32| v.clamp(-1.0, 1.0);
    pad.left_x = clamp(sticks[0][0]);
    pad.left_y = clamp(sticks[0][1]);
    pad.right_x = clamp(sticks[1][0] + s.stick.0);
    pad.right_y = clamp(sticks[1][1] + s.stick.1);
    pad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_line_replaces_the_default_inputs_of_its_target() {
        let p = Profile::parse("sensitivity = 2\n[foot]\nX = Mouse4, Space\n[car]\nRT = Up\ncar_toggle = F5\n");
        assert_eq!(p.sensitivity, 2.0);
        assert_eq!(p.car_toggle, 0x74);
        let x = p.foot.iter().find(|(t, _)| *t == Target::Button(X)).unwrap();
        assert_eq!(x.1, vec![Input::Key(0x05), Input::Key(0x20)]);
        let rt = p.car.iter().find(|(t, _)| *t == Target::RightTrigger).unwrap();
        assert_eq!(rt.1, vec![Input::Key(0x26)]);
    }

    #[test]
    fn f1_and_f3_are_not_inputs() {
        assert_eq!(input("F1"), None);
        assert_eq!(input("F3"), None);
        assert_eq!(input("F5"), Some(Input::Key(0x74)));
    }
}
