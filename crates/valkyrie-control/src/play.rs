//! Playing a session in a window: what is pressed becomes commands, so that the journal holds
//! it and a replay needs no keyboard.

use crate::{Answer, Caller, Command, Session};
use valkyrie_core::Result;
use valkyrie_engine::{Binding, Input, Playable, Snapshot};

/// Who the commands of the person at the keyboard come from.
const PLAYER: &str = "player";

impl Playable for Session {
    fn rate(&self) -> u32 {
        self.world().clock().rate()
    }

    fn bindings(&self) -> Vec<Binding> {
        self.world().resource::<Input>().map(|i| i.bindings().to_vec()).unwrap_or_default()
    }

    fn press(&mut self, action: &str, value: f32) -> Result<()> {
        let command = Command::Input { action: action.to_string(), value };
        self.queue(&Caller::local(PLAYER), vec![command]).map(drop)
    }

    fn tick(&mut self) -> Result<()> {
        self.advance(1, &mut |_, _| true)?;
        for answer in self.answers(&Caller::local(PLAYER)) {
            if let Answer::Refused { mut errors, .. } = answer
                && !errors.is_empty()
            {
                return Err(errors.remove(0));
            }
        }
        Ok(())
    }

    fn snapshot(&mut self) -> Result<Snapshot> {
        self.picture_of()
    }
}
