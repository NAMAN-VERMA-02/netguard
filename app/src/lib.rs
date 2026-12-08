//! netguard: keeps background apps off phone hotspots and tracks a daily data budget.
//! The logic lives in this library so its tests run without the admin manifest the app binary carries.
pub mod budget;
pub mod config;
pub mod policy;
pub mod report;
pub mod setup;
pub mod wfp;
pub mod win;
