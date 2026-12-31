//! What the keyboard, mouse and controller hold, and what that makes each action's value. The
//! reading of real devices is in the window; this part needs none.

use crate::Binding;
use std::collections::BTreeSet;

/// The names a binding's `keys` and `negative` may use, besides `A` to `Z`, `0` to `9` and `F1`
/// to `F12`, each with its Windows virtual-key code.
pub(crate) const NAMED_KEYS: [(&str, u16); 15] = [
    ("MouseLeft", 1),
    ("MouseRight", 2),
    ("MouseMiddle", 4),
    ("Backspace", 8),
    ("Tab", 9),
    ("Enter", 13),
    ("Shift", 16),
    ("Control", 17),
    ("Alt", 18),
    ("Escape", 27),
    ("Space", 32),
    ("Left", 37),
    ("Up", 38),
    ("Right", 39),
    ("Down", 40),
];

/// Controller buttons, each with its bit as XInput reports them.
pub(crate) const PAD_BUTTONS: [(&str, u16); 14] = [
    ("DPadUp", 0x1),
    ("DPadDown", 0x2),
    ("DPadLeft", 0x4),
    ("DPadRight", 0x8),
    ("Start", 0x10),
    ("Back", 0x20),
    ("LeftThumb", 0x40),
    ("RightThumb", 0x80),
    ("LB", 0x100),
    ("RB", 0x200),
    ("A", 0x1000),
    ("B", 0x2000),
    ("X", 0x4000),
    ("Y", 0x8000),
];

/// Controller sticks and triggers, in the order of [`Pad::axes`].
pub(crate) const PAD_AXES: [&str; 6] =
    ["LeftStickX", "LeftStickY", "RightStickX", "RightStickY", "LeftTrigger", "RightTrigger"];

/// The virtual-key code of a key or mouse button named in a binding.
pub(crate) fn key_code(name: &str) -> Option<u16> {
    let bytes = name.as_bytes();
    if let [one] = bytes
        && (one.is_ascii_uppercase() || one.is_ascii_digit())
    {
        return Some(u16::from(*one));
    }
    let function = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n));
    if let Some(n) = function {
        return Some(111 + n);
    }
    NAMED_KEYS.iter().find(|k| k.0 == name).map(|k| k.1)
}

pub(crate) fn is_pad_name(name: &str) -> bool {
    PAD_AXES.contains(&name) || PAD_BUTTONS.iter().any(|b| b.0 == name)
}

/// One controller's state.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Pad {
    pub buttons: u16,
    /// As [`PAD_AXES`]: sticks -1 to 1, right and up positive; triggers 0 to 1.
    pub axes: [f32; 6],
}

/// A stick's or trigger's reading from its raw value, with the dead middle taken out so that
/// the rest still covers the whole range.
pub(crate) fn axis(raw: f32, dead: f32, full: f32) -> f32 {
    let size = ((raw.abs() - dead) / (full - dead)).clamp(0.0, 1.0);
    // In steps of 1/128, so that a resting hand does not send a new value every tick.
    (size * 128.0).round() / 128.0 * if raw < 0.0 { -1.0 } else { 1.0 }
}

/// What is held now.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held {
    pub keys: BTreeSet<u16>,
    pub pad: Option<Pad>,
}

impl Held {
    /// An action's value, -1 to 1: the keyboard's or the controller's, whichever is further
    /// from rest.
    pub(crate) fn value(&self, binding: &Binding) -> f32 {
        let any = |names: &[String]| names.iter().any(|n| key_code(n).is_some_and(|k| self.keys.contains(&k)));
        let keys = f32::from(u8::from(any(&binding.keys))) - f32::from(u8::from(any(&binding.negative)));
        let pad = self.pad.map_or(0.0, |pad| {
            let of = |name: &String| {
                let axis = PAD_AXES.iter().position(|a| a == name).map(|i| pad.axes[i]);
                let button =
                    PAD_BUTTONS.iter().find(|b| b.0 == name).map(|b| f32::from(u8::from(pad.buttons & b.1 != 0)));
                axis.or(button).unwrap_or(0.0)
            };
            binding.pad.iter().map(of).fold(0.0, |far: f32, v| if v.abs() > far.abs() { v } else { far })
        });
        if pad.abs() > keys.abs() { pad } else { keys }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(keys: &[&str], negative: &[&str], pad: &[&str]) -> Binding {
        let list = |n: &[&str]| n.iter().map(|s| s.to_string()).collect();
        Binding { name: "x".into(), docs: String::new(), keys: list(keys), negative: list(negative), pad: list(pad) }
    }

    #[test]
    fn keys_and_controller_give_one_value() {
        let steer = binding(&["D", "Right"], &["A"], &["LeftStickX", "DPadRight"]);
        let mut held = Held::default();
        assert_eq!(held.value(&steer), 0.0);
        held.keys.insert(key_code("A").unwrap());
        assert_eq!(held.value(&steer), -1.0);
        held.keys.insert(key_code("Right").unwrap());
        assert_eq!(held.value(&steer), 0.0, "both ways at once");
        held.keys.clear();
        held.pad = Some(Pad { axes: [-0.5, 0.0, 0.0, 0.0, 0.0, 0.0], ..Pad::default() });
        assert_eq!(held.value(&steer), -0.5);
        held.keys.insert(key_code("D").unwrap());
        assert_eq!(held.value(&steer), 1.0, "a key is further from rest");
        held.keys.clear();
        held.pad = Some(Pad { buttons: 0x8, ..Pad::default() });
        assert_eq!(held.value(&steer), 1.0);
        held.pad = None;
        assert_eq!(held.value(&steer), 0.0, "unplugged");
    }

    #[test]
    fn names_are_known_or_not() {
        let known = ["A", "7", "F1", "F12", "Space", "MouseRight"];
        assert_eq!(known.map(|n| key_code(n).is_some()), [true; 6]);
        assert_eq!(["a", "F0", "F13", "Spacebar", ""].map(key_code), [None; 5]);
        assert!(is_pad_name("RightTrigger") && is_pad_name("LB") && !is_pad_name("L1"));
    }

    #[test]
    fn the_dead_middle_of_a_stick_is_rest() {
        assert_eq!(axis(5000.0, 7849.0, 32767.0), 0.0);
        assert_eq!(axis(32767.0, 7849.0, 32767.0), 1.0);
        assert_eq!(axis(-32768.0, 7849.0, 32767.0), -1.0);
        let half = axis(20308.0, 7849.0, 32767.0);
        assert!((half - 0.5).abs() < 0.01, "{half}");
    }
}
