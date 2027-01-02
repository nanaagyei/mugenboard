uniffi::setup_scaffolding!();

pub mod agent;
pub mod agents;
pub mod ai;
mod apply;
mod attachments;
pub mod canvas;
pub mod checklist;
pub mod cli;
mod clock;
pub mod command_setup;
pub mod comments;
pub mod connector;
mod db;
mod dependencies;
mod discard;
mod error;
mod external_import;
mod feed;
pub mod ffi;
mod git;
pub mod github;
mod model;
pub mod news;
mod people;
pub mod picture;
pub mod planning;
mod process;
pub mod quick;
pub mod reminders;
pub mod repeat;
mod restore;
mod search;
pub mod share;
mod store;
mod transfer;
pub mod updates;
pub mod usage;
pub mod views;
pub mod web_image;
pub mod worktree;

pub use attachments::AttachmentCopies;
pub use error::CoreError;
pub use git::{CommitDetails, GitCommit};
pub use model::{
    AgentSession, Attachment, Cycle, ItemLink, Lane, LinkKind, Module, NewProject, OutsideLink, Pin, PinKind, Priority,
    Project, SwimlaneMove, TaskChange, TaskItem, TaskKind, TaskLabel, TaskStatus, ThemeMode, TimeEntry,
};
pub use people::{Member, MemberState, Profile, initials};
pub use search::SearchResults;
pub use share::AttachmentNote;
pub use store::ProjectStore;
pub use transfer::{BundleSummary, ImportMode, ImportSummary};

/// The `openboard` command, for the app's executable when it starts under that name.
#[uniffi::export]
pub fn run_command_line(arguments: Vec<String>) -> i32 {
    cli::run(arguments)
}
