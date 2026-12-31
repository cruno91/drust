//! Background jobs, scheduled tasks, the site log and the status report.

mod error;
mod jobs;
mod log;
mod permission;
mod runner;
mod status;
mod tasks;

pub use error::{Error, Result, describe};
pub use jobs::{
    JobCounts, JobDescription, JobError, JobHandler, JobSummary, counts as job_counts,
    delete_failed, enqueue, failed as failed_jobs, failed_one as failed_job, retry,
};
pub use log::{
    AUDIT, LogEntry, LogFilter, LogLayer, LogWriter, PAGE_SIZE, entries as log_entries, log_layer,
};
pub use permission::{VIEW_SITE_REPORTS, permissions};
pub use runner::System;
pub use status::{
    CheckResult, DATABASE_TITLE, Severity, StatusCheck, StatusChecks, built_in_checks,
};
pub use tasks::{ScheduledTask, TaskStatus, built_in_tasks};
