//! agent-status: a live status pane for Claude Code sessions.
//!
//! The files under the state directory are the API (see `store`); agents post
//! `key: value` patches (`format`); `model` folds events into what the pane shows;
//! `render` draws it.

pub mod answer;
pub mod artifacts;
pub mod cli;
pub mod format;
pub mod draft;
pub mod drift;
pub mod fresh;
pub mod gloss;
pub mod graphics;
pub mod hooks;
pub mod inbox;
pub mod input;
pub mod host;
pub mod keys;
pub mod kitty;
pub mod menu;
pub mod model;
pub mod open;
pub mod panel;
pub mod preview;
pub mod prompts;
pub mod refresh;
pub mod render;
pub mod rhythm;
pub mod show;
pub mod store;
pub mod viewmodel;
pub mod window;
