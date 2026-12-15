//! File and folder transfers over a session's SFTP channel. Each transfer runs in its
//! own tokio task and reports through events (the id is chosen by the frontend, which
//! subscribes before starting it):
//! - `transfer:{id}:status`   — `TransferStatus`
//! - `transfer:{id}:progress` — `TransferProgress` (throttled)
//! - `transfer:{id}:conflict` — `ConflictRequest`, answered with `answer_transfer_conflict`
//!
//! A transfer first walks its sources to build a plan (so progress has a total), then
//! copies file by file. An existing destination file is never replaced without the
//! user's answer. Symlinks inside folders are skipped rather than followed. A cancelled
//! or failed transfer removes the file it was writing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, watch};
use uuid::Uuid;

use super::paths;
use crate::error::{AppError, AppResult};
use crate::session::EventSink;

const CHUNK: usize = 256 * 1024;
/// Files plus folders in one transfer.
const MAX_ITEMS: usize = 100_000;
const MAX_DEPTH: usize = 64;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);
/// Names of skipped items sent with the final status; the rest are only counted.
const MAX_SKIPPED_NAMES: usize = 20;

/// What to copy. Local paths come from a native dialog, never from the frontend.
pub enum Request {
    Upload {
        sources: Vec<PathBuf>,
        remote_dir: String,
    },
    Download {
        sources: Vec<String>,
        local_dir: PathBuf,
    },
}

/// The user's answer to "the destination already exists".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictDecision {
    Overwrite,
    Skip,
    OverwriteAll,
    SkipAll,
    Cancel,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum TransferStatus {
    Scanning,
    #[serde(rename_all = "camelCase")]
    Running {
        files_total: usize,
        bytes_total: u64,
    },
    #[serde(rename_all = "camelCase")]
    Done {
        files: usize,
        skipped_count: usize,
        skipped: Vec<String>,
    },
    Cancelled,
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgress {
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// Path of the current file relative to what was picked.
    pub current: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictRequest {
    /// Path relative to what was picked.
    pub name: String,
    /// Full destination path.
    pub destination: String,
    pub source_size: u64,
    pub existing_size: Option<u64>,
}

type ConflictSlot = Arc<Mutex<Option<oneshot::Sender<ConflictDecision>>>>;

struct Control {
    cancel: watch::Sender<bool>,
    conflict: ConflictSlot,
}

/// Running transfers keyed by the frontend's transfer id.
#[derive(Default)]
pub struct TransferManager {
    transfers: Mutex<HashMap<Uuid, Control>>,
}

fn lock_err() -> AppError {
    AppError::Internal("transfer table lock poisoned".into())
}

impl TransferManager {
    /// Registers the transfer and starts its task; progress arrives as events.
    pub fn start(
        self: &Arc<Self>,
        events: Arc<dyn EventSink>,
        sftp: Arc<SftpSession>,
        id: Uuid,
        request: Request,
    ) -> AppResult<()> {
        let (cancel, cancel_rx) = watch::channel(false);
        let conflict: ConflictSlot = Arc::default();
        {
            let mut map = self.transfers.lock().map_err(|_| lock_err())?;
            if map.contains_key(&id) {
                return Err(AppError::InvalidInput(
                    "transfer id is already in use".into(),
                ));
            }
            map.insert(
                id,
                Control {
                    cancel,
                    conflict: conflict.clone(),
                },
            );
        }
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            run(events, sftp, id, request, cancel_rx, conflict).await;
            if let Ok(mut map) = manager.transfers.lock() {
                map.remove(&id);
            }
        });
        Ok(())
    }

    /// Stops a transfer. Succeeds if it has already finished.
    pub fn cancel(&self, id: Uuid) -> AppResult<()> {
        let map = self.transfers.lock().map_err(|_| lock_err())?;
        if let Some(c) = map.get(&id) {
            let _ = c.cancel.send(true);
            // A pending conflict question counts as answered "cancel".
            if let Ok(mut slot) = c.conflict.lock() {
                slot.take();
            }
        }
        Ok(())
    }

    pub fn answer_conflict(&self, id: Uuid, decision: ConflictDecision) -> AppResult<()> {
        let map = self.transfers.lock().map_err(|_| lock_err())?;
        let control = map
            .get(&id)
            .ok_or_else(|| AppError::NotFound(format!("transfer {id}")))?;
        let sender = control
            .conflict
            .lock()
            .map_err(|_| lock_err())?
            .take()
            .ok_or_else(|| AppError::InvalidInput("no question is pending".into()))?;
        let _ = sender.send(decision);
        Ok(())
    }
}

/// Why a transfer stopped early.
enum Stop {
    Cancelled,
    Failed(String),
}

impl From<AppError> for Stop {
    fn from(e: AppError) -> Self {
        Stop::Failed(match e {
            AppError::Sftp(m) | AppError::InvalidInput(m) | AppError::Internal(m) => m,
            other => other.to_string(),
        })
    }
}

fn local_err(what: &str, e: std::io::Error) -> Stop {
    Stop::Failed(format!("{what}: {e}"))
}

fn remote_err(what: &str, e: impl std::fmt::Display) -> Stop {
    Stop::Failed(format!("{what}: {e}"))
}

enum Job {
    RemoteDir(String),
    LocalDir(PathBuf),
    Upload {
        src: PathBuf,
        dest: String,
        size: u64,
        name: String,
    },
    Download {
        src: String,
        dest: PathBuf,
        size: u64,
        name: String,
    },
}

#[derive(Default)]
struct Plan {
    jobs: Vec<Job>,
    files: usize,
    bytes: u64,
    skipped: Vec<String>,
}

impl Plan {
    fn push(&mut self, job: Job) -> Result<(), Stop> {
        if self.jobs.len() >= MAX_ITEMS {
            return Err(Stop::Failed(format!(
                "more than {MAX_ITEMS} files and folders; transfer a smaller selection"
            )));
        }
        if let Job::Upload { size, .. } | Job::Download { size, .. } = &job {
            self.files += 1;
            self.bytes += size;
        }
        self.jobs.push(job);
        Ok(())
    }
}

fn rel(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

async fn plan_upload(sources: &[PathBuf], remote_dir: &str) -> Result<Plan, Stop> {
    let mut plan = Plan::default();
    // (local path, remote destination, display name, depth); a stack keeps each folder's
    // mkdir ahead of its contents.
    let mut stack: Vec<(PathBuf, String, String, usize)> = Vec::new();
    for src in sources.iter().rev() {
        match src.file_name().and_then(|n| n.to_str()) {
            Some(name) if paths::remote_name_ok(name) => stack.push((
                src.clone(),
                paths::join_remote(remote_dir, name),
                name.to_owned(),
                0,
            )),
            _ => plan.skipped.push(src.to_string_lossy().into_owned()),
        }
    }
    while let Some((src, dest, name, depth)) = stack.pop() {
        let meta = tokio::fs::symlink_metadata(&src)
            .await
            .map_err(|e| local_err(&format!("could not read {name}"), e))?;
        if meta.is_file() {
            plan.push(Job::Upload {
                src,
                dest,
                size: meta.len(),
                name,
            })?;
        } else if meta.is_dir() && depth < MAX_DEPTH {
            plan.push(Job::RemoteDir(dest.clone()))?;
            let mut children = Vec::new();
            let mut read = tokio::fs::read_dir(&src)
                .await
                .map_err(|e| local_err(&format!("could not open {name}"), e))?;
            while let Some(entry) = read
                .next_entry()
                .await
                .map_err(|e| local_err(&format!("could not list {name}"), e))?
            {
                let child = entry.file_name();
                match child.to_str() {
                    Some(n) if paths::remote_name_ok(n) => children.push(n.to_owned()),
                    _ => plan.skipped.push(rel(&name, &child.to_string_lossy())),
                }
            }
            children.sort();
            for child in children.into_iter().rev() {
                stack.push((
                    src.join(&child),
                    paths::join_remote(&dest, &child),
                    rel(&name, &child),
                    depth + 1,
                ));
            }
        } else {
            // Symlinks, devices, or folders nested too deep.
            plan.skipped.push(name);
        }
    }
    Ok(plan)
}

async fn plan_download(
    sftp: &SftpSession,
    sources: &[String],
    local_dir: &std::path::Path,
) -> Result<Plan, Stop> {
    let mut plan = Plan::default();
    // (remote path, local destination, display name, depth)
    let mut stack: Vec<(String, PathBuf, String, usize)> = Vec::new();
    for src in sources.iter().rev() {
        paths::check_remote_path(src)?;
        match paths::remote_file_name(src) {
            Some(name) if paths::local_name_ok(name) => {
                stack.push((src.clone(), local_dir.join(name), name.to_owned(), 0));
            }
            _ => plan.skipped.push(src.clone()),
        }
    }
    while let Some((src, dest, name, depth)) = stack.pop() {
        // A picked item is followed if it is a link; items inside folders are not.
        let meta = if depth == 0 {
            sftp.metadata(src.as_str()).await
        } else {
            sftp.symlink_metadata(src.as_str()).await
        }
        .map_err(|e| remote_err(&format!("could not read {name}"), e))?;
        let kind = meta.file_type();
        if kind.is_file() {
            plan.push(Job::Download {
                src,
                dest,
                size: meta.size.unwrap_or(0),
                name,
            })?;
        } else if kind.is_dir() && depth < MAX_DEPTH {
            plan.push(Job::LocalDir(dest.clone()))?;
            let read = sftp
                .read_dir(src.as_str())
                .await
                .map_err(|e| remote_err(&format!("could not list {name}"), e))?;
            let mut children: Vec<String> = Vec::new();
            for entry in read {
                let child = entry.file_name();
                if paths::local_name_ok(&child) {
                    children.push(child);
                } else {
                    plan.skipped.push(rel(&name, &child));
                }
                if children.len() + plan.jobs.len() > MAX_ITEMS {
                    return Err(Stop::Failed(format!(
                        "more than {MAX_ITEMS} files and folders; transfer a smaller selection"
                    )));
                }
            }
            children.sort();
            for child in children.into_iter().rev() {
                stack.push((
                    paths::join_remote(&src, &child),
                    dest.join(&child),
                    rel(&name, &child),
                    depth + 1,
                ));
            }
        } else {
            plan.skipped.push(name);
        }
    }
    Ok(plan)
}

/// Result of one "destination exists" question, with "… all" answers remembered.
#[derive(Debug, PartialEq, Eq)]
enum Resolution {
    Write,
    Skip,
    Cancel,
}

#[derive(Default)]
struct ConflictPolicy {
    all: Option<Resolution>,
}

impl ConflictPolicy {
    fn preset(&self) -> Option<Resolution> {
        match self.all {
            Some(Resolution::Write) => Some(Resolution::Write),
            Some(Resolution::Skip) => Some(Resolution::Skip),
            _ => None,
        }
    }

    fn apply(&mut self, d: ConflictDecision) -> Resolution {
        match d {
            ConflictDecision::Overwrite => Resolution::Write,
            ConflictDecision::Skip => Resolution::Skip,
            ConflictDecision::OverwriteAll => {
                self.all = Some(Resolution::Write);
                Resolution::Write
            }
            ConflictDecision::SkipAll => {
                self.all = Some(Resolution::Skip);
                Resolution::Skip
            }
            ConflictDecision::Cancel => Resolution::Cancel,
        }
    }
}

struct Emit {
    events: Arc<dyn EventSink>,
    id: Uuid,
}

impl Emit {
    fn send(&self, kind: &str, payload: &impl Serialize) {
        match serde_json::to_value(payload) {
            Ok(v) => self.events.emit(&format!("transfer:{}:{kind}", self.id), v),
            Err(e) => tracing::error!(error = %e, "could not serialize transfer event"),
        }
    }
}

struct Progress {
    state: TransferProgress,
    last: Option<Instant>,
}

impl Progress {
    fn tick(&mut self, emit: &Emit, force: bool) {
        let now = Instant::now();
        if force
            || self
                .last
                .is_none_or(|t| now.duration_since(t) >= PROGRESS_INTERVAL)
        {
            self.last = Some(now);
            emit.send("progress", &self.state);
        }
    }
}

/// The file being written, removed if the transfer stops before it is complete.
enum Partial {
    Local(PathBuf),
    Remote(String),
}

struct Runner<'a> {
    sftp: &'a SftpSession,
    emit: &'a Emit,
    conflict: &'a ConflictSlot,
    policy: ConflictPolicy,
    progress: Progress,
    partial: &'a Mutex<Option<Partial>>,
    skipped: Vec<String>,
    files: usize,
}

impl Runner<'_> {
    fn set_partial(&self, p: Option<Partial>) {
        if let Ok(mut slot) = self.partial.lock() {
            *slot = p;
        }
    }

    /// Asks (or applies an earlier "… all" answer) when the destination exists.
    async fn resolve(&mut self, req: ConflictRequest) -> Resolution {
        if let Some(r) = self.policy.preset() {
            return r;
        }
        let (tx, rx) = oneshot::channel();
        if let Ok(mut slot) = self.conflict.lock() {
            *slot = Some(tx);
        }
        self.emit.send("conflict", &req);
        match rx.await {
            Ok(d) => self.policy.apply(d),
            Err(_) => Resolution::Cancel,
        }
    }

    /// Returns false if the file was skipped.
    async fn check_conflict(
        &mut self,
        name: &str,
        destination: String,
        source_size: u64,
        existing_size: Option<Option<u64>>,
    ) -> Result<bool, Stop> {
        let Some(existing_size) = existing_size else {
            return Ok(true);
        };
        match self
            .resolve(ConflictRequest {
                name: name.to_owned(),
                destination,
                source_size,
                existing_size,
            })
            .await
        {
            Resolution::Write => Ok(true),
            Resolution::Skip => {
                self.skipped.push(name.to_owned());
                let state = &mut self.progress.state;
                state.files_total = state.files_total.saturating_sub(1);
                state.bytes_total = state.bytes_total.saturating_sub(source_size);
                self.progress.tick(self.emit, true);
                Ok(false)
            }
            Resolution::Cancel => Err(Stop::Cancelled),
        }
    }

    async fn copy<R, W>(&mut self, reader: &mut R, writer: &mut W) -> std::io::Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                return Ok(());
            }
            writer.write_all(&buf[..n]).await?;
            self.progress.state.bytes_done += n as u64;
            self.progress.tick(self.emit, false);
        }
    }

    fn start_file(&mut self, name: &str) {
        self.progress.state.current = name.to_owned();
        self.progress.tick(self.emit, true);
    }

    fn finish_file(&mut self) {
        self.set_partial(None);
        self.files += 1;
        self.progress.state.files_done += 1;
        self.progress.tick(self.emit, true);
    }

    async fn run_job(&mut self, job: Job) -> Result<(), Stop> {
        match job {
            Job::RemoteDir(dest) => {
                match self.sftp.metadata(dest.as_str()).await {
                    Ok(m) if m.file_type().is_dir() => {}
                    Ok(_) => {
                        return Err(Stop::Failed(format!("{dest} exists and is not a folder")));
                    }
                    Err(_) => self
                        .sftp
                        .create_dir(dest.as_str())
                        .await
                        .map_err(|e| remote_err(&format!("could not create {dest}"), e))?,
                }
                Ok(())
            }
            Job::LocalDir(dest) => {
                match tokio::fs::symlink_metadata(&dest).await {
                    Ok(m) if m.is_dir() => {}
                    Ok(_) => {
                        return Err(Stop::Failed(format!(
                            "{} exists and is not a folder",
                            dest.display()
                        )));
                    }
                    Err(_) => tokio::fs::create_dir(&dest).await.map_err(|e| {
                        local_err(&format!("could not create {}", dest.display()), e)
                    })?,
                }
                Ok(())
            }
            Job::Upload {
                src,
                dest,
                size,
                name,
            } => {
                let existing = self.sftp.metadata(dest.as_str()).await.ok();
                if let Some(m) = &existing
                    && m.file_type().is_dir()
                {
                    return Err(Stop::Failed(format!("{dest} is a folder")));
                }
                let existing = existing.map(|m| m.size);
                if !self
                    .check_conflict(&name, dest.clone(), size, existing)
                    .await?
                {
                    return Ok(());
                }
                self.start_file(&name);
                let mut reader = tokio::fs::File::open(&src)
                    .await
                    .map_err(|e| local_err(&format!("could not open {name}"), e))?;
                self.set_partial(Some(Partial::Remote(dest.clone())));
                let mut writer = self
                    .sftp
                    .create(dest.as_str())
                    .await
                    .map_err(|e| remote_err(&format!("could not create {dest}"), e))?;
                self.copy(&mut reader, &mut writer)
                    .await
                    .map_err(|e| local_err(&format!("could not upload {name}"), e))?;
                writer
                    .close()
                    .await
                    .map_err(|e| local_err(&format!("could not finish {name}"), e))?;
                self.finish_file();
                Ok(())
            }
            Job::Download {
                src,
                dest,
                size,
                name,
            } => {
                let existing = tokio::fs::symlink_metadata(&dest).await.ok();
                if let Some(m) = &existing
                    && !m.is_file()
                {
                    return Err(Stop::Failed(format!(
                        "{} exists and is not a regular file",
                        dest.display()
                    )));
                }
                let existing = existing.map(|m| Some(m.len()));
                if !self
                    .check_conflict(&name, dest.display().to_string(), size, existing)
                    .await?
                {
                    return Ok(());
                }
                self.start_file(&name);
                let mut reader = self
                    .sftp
                    .open(src.as_str())
                    .await
                    .map_err(|e| remote_err(&format!("could not open {src}"), e))?;
                self.set_partial(Some(Partial::Local(dest.clone())));
                let mut writer = tokio::fs::File::create(&dest)
                    .await
                    .map_err(|e| local_err(&format!("could not create {}", dest.display()), e))?;
                self.copy(&mut reader, &mut writer)
                    .await
                    .map_err(|e| local_err(&format!("could not download {name}"), e))?;
                writer
                    .flush()
                    .await
                    .map_err(|e| local_err(&format!("could not write {name}"), e))?;
                drop(writer);
                let _ = reader.close().await;
                self.finish_file();
                Ok(())
            }
        }
    }
}

async fn execute(
    sftp: &SftpSession,
    emit: &Emit,
    request: Request,
    conflict: &ConflictSlot,
    partial: &Mutex<Option<Partial>>,
) -> Result<(usize, Vec<String>), Stop> {
    emit.send("status", &TransferStatus::Scanning);
    let plan = match &request {
        Request::Upload {
            sources,
            remote_dir,
        } => {
            paths::check_remote_path(remote_dir)?;
            plan_upload(sources, remote_dir).await?
        }
        Request::Download { sources, local_dir } => plan_download(sftp, sources, local_dir).await?,
    };
    emit.send(
        "status",
        &TransferStatus::Running {
            files_total: plan.files,
            bytes_total: plan.bytes,
        },
    );
    let mut runner = Runner {
        sftp,
        emit,
        conflict,
        policy: ConflictPolicy::default(),
        progress: Progress {
            state: TransferProgress {
                files_done: 0,
                files_total: plan.files,
                bytes_done: 0,
                bytes_total: plan.bytes,
                current: String::new(),
            },
            last: None,
        },
        partial,
        skipped: plan.skipped,
        files: 0,
    };
    for job in plan.jobs {
        runner.run_job(job).await?;
    }
    Ok((runner.files, runner.skipped))
}

async fn run(
    events: Arc<dyn EventSink>,
    sftp: Arc<SftpSession>,
    id: Uuid,
    request: Request,
    mut cancel: watch::Receiver<bool>,
    conflict: ConflictSlot,
) {
    let emit = Emit { events, id };
    let upload = matches!(request, Request::Upload { .. });
    tracing::info!(transfer = %id, direction = if upload { "upload" } else { "download" }, "transfer started");
    let partial = Mutex::new(None);
    let result = tokio::select! {
        r = execute(&sftp, &emit, request, &conflict, &partial) => r,
        _ = cancel.wait_for(|c| *c) => Err(Stop::Cancelled),
    };
    if result.is_err() {
        let left = partial.lock().ok().and_then(|mut p| p.take());
        match left {
            Some(Partial::Local(path)) => {
                let _ = tokio::fs::remove_file(path).await;
            }
            Some(Partial::Remote(path)) => {
                let _ = sftp.remove_file(path).await;
            }
            None => {}
        }
    }
    match result {
        Ok((files, skipped)) => {
            tracing::info!(transfer = %id, files, skipped = skipped.len(), "transfer finished");
            let skipped_count = skipped.len();
            emit.send(
                "status",
                &TransferStatus::Done {
                    files,
                    skipped_count,
                    skipped: skipped.into_iter().take(MAX_SKIPPED_NAMES).collect(),
                },
            );
        }
        Err(Stop::Cancelled) => {
            tracing::info!(transfer = %id, "transfer cancelled");
            emit.send("status", &TransferStatus::Cancelled);
        }
        Err(Stop::Failed(message)) => {
            tracing::warn!(transfer = %id, error = %message, "transfer failed");
            emit.send("status", &TransferStatus::Error { message });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_answers_are_remembered_only_for_all() {
        let mut p = ConflictPolicy::default();
        assert_eq!(p.preset(), None);
        assert_eq!(p.apply(ConflictDecision::Overwrite), Resolution::Write);
        assert_eq!(p.preset(), None);
        assert_eq!(p.apply(ConflictDecision::Skip), Resolution::Skip);
        assert_eq!(p.preset(), None);
        assert_eq!(p.apply(ConflictDecision::SkipAll), Resolution::Skip);
        assert_eq!(p.preset(), Some(Resolution::Skip));
        assert_eq!(p.apply(ConflictDecision::OverwriteAll), Resolution::Write);
        assert_eq!(p.preset(), Some(Resolution::Write));
        assert_eq!(p.apply(ConflictDecision::Cancel), Resolution::Cancel);
    }

    #[test]
    fn decisions_deserialize_camel_case() {
        let d: ConflictDecision = serde_json::from_str("\"overwriteAll\"").unwrap();
        assert_eq!(d, ConflictDecision::OverwriteAll);
        assert!(serde_json::from_str::<ConflictDecision>("\"rm -rf\"").is_err());
    }

    #[test]
    fn statuses_serialize_with_state_tag() {
        let v = serde_json::to_value(TransferStatus::Running {
            files_total: 2,
            bytes_total: 10,
        })
        .unwrap();
        assert_eq!(v["state"], "running");
        assert_eq!(v["filesTotal"], 2);
        let v = serde_json::to_value(TransferStatus::Done {
            files: 1,
            skipped_count: 0,
            skipped: vec![],
        })
        .unwrap();
        assert_eq!(v["skippedCount"], 0);
    }

    #[test]
    fn unknown_transfers() {
        let m = TransferManager::default();
        let id = Uuid::new_v4();
        assert!(m.cancel(id).is_ok());
        assert!(matches!(
            m.answer_conflict(id, ConflictDecision::Skip),
            Err(AppError::NotFound(_))
        ));
    }

    fn temp_tree() -> PathBuf {
        let root = std::env::temp_dir().join(format!("nightprowl-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(root.join("dir/sub")).unwrap();
        std::fs::write(root.join("dir/a.txt"), b"aaa").unwrap();
        std::fs::write(root.join("dir/sub/b.bin"), b"bbbbb").unwrap();
        std::fs::write(root.join("top.txt"), b"t").unwrap();
        root
    }

    #[tokio::test]
    async fn upload_plan_walks_folders_in_order() {
        let root = temp_tree();
        let plan = plan_upload(&[root.join("dir"), root.join("top.txt")], "/srv/up")
            .await
            .ok()
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let shown: Vec<String> = plan
            .jobs
            .iter()
            .map(|j| match j {
                Job::RemoteDir(d) => format!("mkdir {d}"),
                Job::Upload { dest, name, .. } => format!("put {name} -> {dest}"),
                _ => "?".into(),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "mkdir /srv/up/dir",
                "put dir/a.txt -> /srv/up/dir/a.txt",
                "mkdir /srv/up/dir/sub",
                "put dir/sub/b.bin -> /srv/up/dir/sub/b.bin",
                "put top.txt -> /srv/up/top.txt",
            ]
        );
        assert_eq!(plan.files, 3);
        assert_eq!(plan.bytes, 9);
        assert!(plan.skipped.is_empty());
    }
}
