//! Soulshale Simple Tablist: a custom, animated tab list.
//!
//! Pure logic (no server needed, unit tested): [`markup`], [`anim`], [`model`] (the config),
//! [`select`] (which tab a player sees, names, order) and [`template`] (the text pipeline).
//! The host layer (wired last) reads facts about players, renders and sends.

#![forbid(unsafe_code)]

pub mod anim;
pub mod markup;
pub mod model;
pub mod select;
pub mod template;
