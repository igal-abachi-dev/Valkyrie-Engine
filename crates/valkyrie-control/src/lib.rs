//! The one door for every change from outside: agent, command line, network or replay.
//!
//! - [`Command`]: what may be asked for. Who asks is said by the connection ([`Caller`]).
//! - [`Session`]: applies commands all or nothing, with transactions, undo, a journal,
//!   checkpoints, replay and branches.
//! - [`Rule`]: what must never happen, checked after every tick.
//! - [`call`] and [`tools`]: the one list of tools behind the command line and MCP.
//!
//! # Example
//!
//! ```
//! use valkyrie_control::{Around, Caller, Session, call};
//! use valkyrie_engine::{Empty, Settings};
//! use serde_json::json;
//! use std::sync::Arc;
//!
//! let mut session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
//! let (me, mut yes) = (Caller::local("me"), |_, _| true);
//! let mut around = Around { folder: ".".as_ref(), progress: &mut yes };
//! let spawn = json!({"commands": [{"op": "spawn", "components": {"Transform": {}}}]});
//! call(&mut session, &me, "edit", &spawn, &mut around).unwrap();
//! let found = call(&mut session, &me, "query", &json!({"with": ["Transform"]}), &mut around).unwrap();
//! assert_eq!(found["total"], 1);
//! ```
#![forbid(unsafe_code)]

mod apply;
mod command;
mod core;
mod journal;
mod observe;
mod play;
mod query;
mod render;
mod rules;
mod session;
mod tools;
mod value;

pub use command::{Action, Command, Question, Values};
pub use journal::Reload;
pub use journal::{ENGINE_VERSION, JOURNAL_FORMAT, Journal};
pub use query::{Compare, Condition, FieldPath};
pub use rules::{Check, Failure, Rule};
pub use session::{
    Answer, BranchResult, Builder, Caller, Difference, Limits, Outcome, ReplayReport, Rights, RunReport, Session,
};
pub use tools::{Around, Right, ToolInfo, call, error_json, tools};
