//! Version reading and the plugin list. The pane itself is the binary.
//!
//! Host tests live with this library. The binary exports a `pipe` symbol for
//! Zellij, and that name collides with process setup if a test spawns a command.

pub mod attest;
pub mod catalog;
pub mod paint;
