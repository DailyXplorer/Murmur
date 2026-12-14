//! The on-device speech models, shared by dictation and meetings: one
//! download per Mac, every file pinned and checked by SHA-256 (`manifest`).
//! On Apple silicon they live in `app_data/meetings/models`, laid out as
//! FluidAudio expects, and load once after the download so Core ML compiles
//! them for this Mac. A marker holding the manifest's id is written last,
//! so "ready" survives restarts and a half-finished download never counts.
//! Another records the macOS build they were compiled for: at the first
//! launch on a new one, ready models compile again in the background.
//! Models an earlier version downloaded are checked file by file and only
//! the differing files are fetched again. An optional source (the CTC model
//! that boosts custom words) is fetched once the others are ready, with a
//! marker of its own, and never changes the state. Models ready with the
//! previous speech model (v3 or Ultra) stay ready and in use until the
//! replacement has been checked and prepared.

mod app;
pub mod download;
pub mod manifest;
mod pinned;
pub mod verify;

pub use crate::meetings::helper::AnalysisSupport;
pub use app::{init, init_headless, switch_if_asked};

use serde::Serialize;
use specta::Type;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

use crate::{OperationId, ProcessingOperation};
use download::{DownloadFailure, Fetch, Stopped};
use manifest::{Asr, ModelFile, Source};

const READY_MARKER: &str = ".murmur-ready";
/// Holds the optional sources' id once their files are all in place.
const OPTIONAL_MARKER: &str = ".murmur-optional";
const FLUID_REVISION_MARKER: &str = ".fluidaudio-revision";
/// The macOS build Core ML last compiled the models for.
const OS_BUILD_MARKER: &str = ".murmur-os-build";
/// Progress is sent at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

#[derive(Serialize, Debug, Clone, PartialEq, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LocalModelState {
    /// This Mac cannot run the models.
    Unsupported {
        support: AnalysisSupport,
    },
    Missing,
    Downloading {
        done_bytes: u64,
        total_bytes: u64,
    },
    /// Checking models an earlier version downloaded, or loading new ones
    /// once so they are compiled for this Mac.
    Preparing,
    Ready,
    /// Ready models Core ML compiles again, in the background, for the
    /// macOS version this Mac now runs.
    Optimizing,
    Failed {
        reason: DownloadFailure,
    },
}

#[derive(Serialize, Debug, Clone, PartialEq, Type, tauri_specta::Event)]
pub struct LocalModelStatus {
    pub state: LocalModelState,
    /// Which licence to show. During an upgrade the old marker wins.
    pub cohere: bool,
    /// What the download takes on this Mac.
    pub size_bytes: u64,
    /// What a download that stopped, missing or failed, left on this Mac.
    /// Deleting the models frees it.
    pub kept_bytes: u64,
}

/// Dictation moved to this Mac, as the user asked, once the model was ready.
#[derive(Serialize, Debug, Clone, Type, tauri_specta::Event)]
pub struct SwitchedToLocal {}

pub enum Prepared {
    Done,
    Cancelled,
    Failed,
}

pub type PrepareFuture = Pin<Box<dyn Future<Output = Prepared> + Send>>;

/// What the models need from the app. Tests pass a fake.
pub trait Host: Send + Sync + 'static {
    fn notify(&self, status: LocalModelStatus);
    /// Saves whether a download should resume at the next launch.
    fn remember_wanted(&self, wanted: bool);
    fn free_bytes(&self, dir: &Path) -> Option<u64>;
    /// Loads the downloaded models once, offline.
    fn prepare(&self, dir: PathBuf, operation: ProcessingOperation) -> PrepareFuture;
    /// The macOS build `prepare` compiles the models for, `None` where it
    /// compiles nothing.
    fn os_build(&self) -> Option<String> {
        None
    }
    /// Whether the optional sources are wanted now. Windows fetches its
    /// speaker model only for a user who has Meetings on.
    fn optional_wanted(&self) -> bool {
        true
    }
    /// Whether a meeting start fetches the optional files ready models
    /// lack. A Mac fetches them at launch and after a download only.
    fn optional_at_meeting_start(&self) -> bool {
        true
    }
}

/// What the models folder holds, by its ready marker.
#[derive(Debug, PartialEq, Eq)]
enum OnDisk {
    Current,
    /// Ready with the previous speech model, which runs until the current
    /// one is ready beside it.
    Previous,
    /// Models from before this manifest, never checked against it.
    Earlier,
    Absent,
}

pub struct LocalModels {
    dir: PathBuf,
    sources: &'static [Source],
    support: AnalysisSupport,
    base_url: String,
    host: Arc<dyn Host>,
    state: watch::Sender<LocalModelState>,
    download: Mutex<Option<ProcessingOperation>>,
    /// The optional sources' fetch, which ready models run on their own.
    optional: Mutex<Option<ProcessingOperation>>,
    /// The download slot's operation is `start_upgrade`'s, which a delete
    /// cancels instead of being refused.
    upgrading: AtomicBool,
    recognizer: Arc<tokio::sync::RwLock<()>>,
}

impl LocalModels {
    pub fn new(
        dir: PathBuf,
        sources: &'static [Source],
        support: AnalysisSupport,
        base_url: String,
        host: Arc<dyn Host>,
    ) -> Arc<Self> {
        let models = Self {
            dir,
            sources,
            support,
            base_url,
            host,
            state: watch::channel(LocalModelState::Missing).0,
            download: Mutex::new(None),
            optional: Mutex::new(None),
            upgrading: AtomicBool::new(false),
            recognizer: Arc::default(),
        };
        let state = if support != AnalysisSupport::Available {
            LocalModelState::Unsupported { support }
        } else {
            match models.on_disk() {
                OnDisk::Current | OnDisk::Previous => LocalModelState::Ready,
                OnDisk::Earlier => LocalModelState::Preparing,
                OnDisk::Absent => LocalModelState::Missing,
            }
        };
        models.state.send_replace(state);
        Arc::new(models)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn status(&self) -> LocalModelStatus {
        let state = self.state.borrow().clone();
        let kept_bytes = match state {
            LocalModelState::Missing | LocalModelState::Failed { .. } => dir_bytes(&self.dir),
            _ => 0,
        };
        LocalModelStatus {
            cohere: manifest::uses_nano() && asr_in_use(&self.dir).is_nano(),
            state,
            size_bytes: manifest::total_bytes(self.sources),
            kept_bytes,
        }
    }

    pub fn state(&self) -> LocalModelState {
        self.state.borrow().clone()
    }

    /// The models can run. While they are compiled again for this macOS
    /// build they still can: a load waits for the compile.
    pub fn is_ready(&self) -> bool {
        matches!(
            *self.state.borrow(),
            LocalModelState::Ready | LocalModelState::Optimizing
        )
    }

    pub fn subscribe(&self) -> watch::Receiver<LocalModelState> {
        self.state.subscribe()
    }

    /// The sources dictation waits for.
    fn required(&self) -> impl Iterator<Item = &'static Source> + Send + 'static {
        self.sources.iter().filter(|source| !source.optional)
    }

    fn set(&self, state: LocalModelState) {
        self.state.send_replace(state);
        self.host.notify(self.status());
    }

    fn download_slot(&self) -> std::sync::MutexGuard<'_, Option<ProcessingOperation>> {
        self.download
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn optional_slot(&self) -> std::sync::MutexGuard<'_, Option<ProcessingOperation>> {
        self.optional
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn on_disk(&self) -> OnDisk {
        match std::fs::read_to_string(self.dir.join(READY_MARKER)) {
            Ok(id) if id == manifest::id(self.required()) => OnDisk::Current,
            Ok(id) if Asr::previous(&id, manifest::uses_nano()).is_some() => OnDisk::Previous,
            Ok(_) => OnDisk::Earlier,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => OnDisk::Absent,
            Err(_) => OnDisk::Earlier,
        }
    }

    /// At launch: checks models from an earlier version, and resumes a
    /// download the user asked for before the app quit. Ready models of the
    /// previous speech model fetch the current one. Others are compiled
    /// again if macOS changed since, then get the optional files they lack.
    pub fn resume_on_launch(self: &Arc<Self>, wanted: bool) {
        let state = self.state.borrow().clone();
        match state {
            LocalModelState::Preparing => self.start_download(),
            LocalModelState::Missing if wanted => self.start_download(),
            LocalModelState::Ready if self.on_disk() == OnDisk::Previous => self.start_upgrade(),
            LocalModelState::Ready => {
                // A quit between the new ready marker and the delete left it.
                self.remove_previous();
                if self.compiled_for_another_build() {
                    self.start_recompile();
                } else {
                    self.start_optional();
                }
            }
            _ => {}
        }
    }

    /// Fetches the current speech model beside the previous one, which
    /// stays ready and in use meanwhile: the state does not change until
    /// the switch. A failure is logged, and the next launch tries again.
    fn start_upgrade(self: &Arc<Self>) {
        let operation = {
            let mut slot = self.download_slot();
            if slot.is_some() {
                return;
            }
            let operation = ProcessingOperation::new(OperationId(0));
            *slot = Some(operation.clone());
            self.upgrading.store(true, Ordering::SeqCst);
            operation
        };
        let models = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let result = models.fetch(&operation, false, &|_| {}).await;
            let mut slot = models.download_slot();
            *slot = None;
            models.upgrading.store(false, Ordering::SeqCst);
            match result {
                Ok(()) => {
                    log::info!("Local models switched to the current speech model");
                    models.set(LocalModelState::Ready);
                    // Under the download slot, as a download does: a delete
                    // waiting on it then finds the optional fetch and stops it.
                    models.start_optional();
                }
                Err(Stopped::Cancelled) => {}
                Err(Stopped::Failed(reason)) => {
                    log::warn!("The current speech model was not fetched: {reason:?}")
                }
            }
        });
    }

    /// Deletes the previous speech model's folder, once the current one is
    /// ready. A model it loaded keeps running from the files it opened.
    fn remove_previous(&self) {
        self.remove_obsolete(manifest::PREVIOUS.folder);
        // Ultra is still the active folder on Apple silicon and older Macs.
        if manifest::uses_nano() {
            self.remove_obsolete(manifest::ultra_folder());
        }
    }

    fn remove_obsolete(&self, folder: &str) {
        match std::fs::remove_dir_all(self.dir.join(folder)) {
            Ok(()) => log::info!("Deleted the previous speech model"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::warn!("Cannot delete the previous speech model: {error}"),
        }
    }

    /// The models were compiled for another macOS build than this one, or
    /// before builds were recorded.
    fn compiled_for_another_build(&self) -> bool {
        self.host.os_build().is_some_and(|build| {
            std::fs::read_to_string(self.dir.join(OS_BUILD_MARKER)).ok() != Some(build)
        })
    }

    /// Core ML compiles the models again on their first load after a macOS
    /// update: done here, in the background, so no dictation waits for it.
    /// Holds the download slot, so no download or delete runs meanwhile. A
    /// failed compile leaves the models ready, and the next launch tries again.
    fn start_recompile(self: &Arc<Self>) {
        let operation = {
            let mut slot = self.download_slot();
            if slot.is_some() {
                return;
            }
            let operation = ProcessingOperation::new(OperationId(0));
            *slot = Some(operation.clone());
            operation
        };
        self.set(LocalModelState::Optimizing);
        let models = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let started = Instant::now();
            let result = models.prepare(&operation).await;
            let mut slot = models.download_slot();
            *slot = None;
            match result {
                Ok(()) => log::info!(
                    "Local models compiled for this macOS version in {} ms",
                    started.elapsed().as_millis()
                ),
                Err(Stopped::Cancelled) => {}
                Err(Stopped::Failed(reason)) => {
                    log::warn!(
                        "Compiling the local models for this macOS version failed: {reason:?}"
                    )
                }
            }
            models.set(LocalModelState::Ready);
            // Under the download slot, as in `start_upgrade`.
            models.start_optional();
        });
    }

    /// Deletes the folders of models no source holds any more
    /// (`manifest::RETIRED_FOLDERS`). A failure is logged and left to the next
    /// launch.
    fn remove_retired(&self) {
        for folder in manifest::RETIRED_FOLDERS {
            match std::fs::remove_dir_all(self.dir.join(folder)) {
                Ok(()) => log::info!("Deleted a retired model folder"),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => log::warn!("Cannot delete a retired model folder: {error}"),
            }
        }
    }

    /// The state once no download, check or compile is running.
    pub async fn settled(&self) -> LocalModelState {
        let mut state = self.state.subscribe();
        loop {
            let current = state.borrow_and_update().clone();
            let busy = matches!(
                current,
                LocalModelState::Downloading { .. }
                    | LocalModelState::Preparing
                    | LocalModelState::Optimizing
            );
            if !busy || state.changed().await.is_err() {
                return current;
            }
        }
    }

    /// Waits for a fetch in the background, which leaves the state as it is.
    #[cfg(test)]
    pub(crate) async fn fetched(&self) {
        for _ in 0..60_000 {
            if self.download_slot().is_none() && self.optional_slot().is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the models are still fetching");
    }

    /// Waits until the optional fetch, if one runs, has ended, and tells
    /// whether the optional files are in place. Returns `false` at once if
    /// `operation` is cancelled. A download that just made the models ready
    /// holds its slot until it has started the optional fetch, so it is
    /// waited for too; the background fetch of a newer speech model is not.
    pub async fn wait_optional(&self, operation: &ProcessingOperation) -> bool {
        tokio::select! {
            biased;
            () = operation.cancelled() => false,
            fetched = self.optional_fetched() => fetched,
        }
    }

    /// `wait_optional` without a way to cancel it.
    pub async fn optional_fetched(&self) -> bool {
        // Ready wakes readers while the writer still owns the download
        // slot. Check it first, then the optional slot it hands off to.
        // Reading them in reverse could observe both slots empty across
        // that handoff and skip speaker analysis on a fresh install.
        while (self.download_slot().is_some() && !self.upgrading.load(Ordering::SeqCst))
            || self.optional_slot().is_some()
        {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        optional_in_place(&self.dir, self.sources)
    }

    /// Waits until no download or check is running, then tells whether the
    /// models are ready. Returns `false` at once if `operation` is cancelled.
    pub async fn wait_ready(&self, operation: &ProcessingOperation) -> bool {
        tokio::select! {
            state = self.settled() => state == LocalModelState::Ready,
            () = operation.cancelled() => false,
        }
    }

    /// The models went missing under the helper, which looked for the
    /// speech model `looked_for`: download them again. Not when that model
    /// was replaced since, as the current one is not known to be missing.
    pub fn invalidate(&self, looked_for: Asr) {
        if asr_in_use(&self.dir) != looked_for {
            return;
        }
        let _ = std::fs::remove_file(self.dir.join(READY_MARKER));
        if *self.state.borrow() == LocalModelState::Ready {
            self.set(LocalModelState::Missing);
        }
    }

    /// Next to the models folder, so deleting the models keeps it. Written
    /// when the user deletes the models or cancels their download; a meeting
    /// start then leaves them alone until the user downloads them again.
    fn declined_marker(&self) -> PathBuf {
        self.dir.with_extension("declined")
    }

    pub fn declined(&self) -> bool {
        self.declined_marker().exists()
    }

    /// The user asked for the models.
    pub fn download(self: &Arc<Self>) {
        match std::fs::remove_file(self.declined_marker()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::error!("Cannot clear the declined models marker: {error}"),
        }
        self.host.remember_wanted(true);
        self.start_download();
    }

    /// The user cancelled the download. Partial files stay, so the next
    /// download resumes them.
    pub fn cancel(&self) {
        self.decline();
        if let Some(operation) = self.download_slot().as_ref() {
            operation.cancel();
        }
    }

    fn decline(&self) {
        self.host.remember_wanted(false);
        if let Err(error) = std::fs::write(self.declined_marker(), b"") {
            log::error!("Cannot remember that the models were declined: {error}");
        }
    }

    /// Starts downloading in the background, unless the models are there,
    /// already coming, or cannot run on this Mac.
    pub fn start_download(self: &Arc<Self>) {
        self.start_download_unless(false);
    }

    /// `start_download`, unless the user deleted the models or cancelled
    /// their download, as a meeting start does. Checked under the slot
    /// `delete` holds, so a delete under way wins.
    pub fn download_unless_declined(self: &Arc<Self>) {
        self.start_download_unless(true);
        // Ready models lack only what is optional: the speaker model of
        // Windows, which a user who turned Meetings on after the download
        // has not fetched yet.
        // Under the download slot, as the other starts are: a delete holds
        // it, and a background upgrade of the speech model is not disturbed.
        if !self.host.optional_at_meeting_start() {
            return;
        }
        let slot = self.download_slot();
        if slot.is_none() && self.is_ready() && !self.declined() {
            self.start_optional();
        }
        drop(slot);
    }

    fn start_download_unless(self: &Arc<Self>, declined: bool) {
        if self.support != AnalysisSupport::Available {
            return;
        }
        let operation = {
            let mut slot = self.download_slot();
            if slot.is_some() || self.is_ready() || (declined && self.declined()) {
                return;
            }
            let operation = ProcessingOperation::new(OperationId(0));
            *slot = Some(operation.clone());
            operation
        };
        let earlier = self.on_disk() == OnDisk::Earlier;
        self.set(if earlier {
            LocalModelState::Preparing
        } else {
            LocalModelState::Downloading {
                done_bytes: 0,
                total_bytes: manifest::total_bytes(self.required()),
            }
        });
        let models = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let result = models
                .fetch(&operation, earlier, &|state| models.set(state))
                .await;
            let mut slot = models.download_slot();
            *slot = None;
            match result {
                Ok(()) => {
                    log::info!("Local models ready");
                    models.set(LocalModelState::Ready);
                    models.start_optional();
                }
                Err(Stopped::Cancelled) => models.set(LocalModelState::Missing),
                Err(Stopped::Failed(reason)) => {
                    log::warn!("Local models download failed: {reason:?}");
                    models.set(LocalModelState::Failed { reason });
                }
            }
        });
    }

    /// Fetches the optional files ready models lack, in the background.
    fn start_optional(self: &Arc<Self>) {
        if !self.host.optional_wanted() {
            return;
        }
        let operation = {
            let mut slot = self.optional_slot();
            if slot.is_some() {
                return;
            }
            let operation = ProcessingOperation::new(OperationId(0));
            *slot = Some(operation.clone());
            operation
        };
        let models = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            models.fetch_optional(&operation).await;
            *models.optional_slot() = None;
        });
    }

    /// Cancels the optional fetch and waits for it to stop, so it writes
    /// nothing more into the folder.
    fn stop_optional(&self) -> Result<(), String> {
        if let Some(operation) = self.optional_slot().as_ref() {
            operation.cancel();
        }
        wait_until_stopped(|| self.optional_slot().is_none())
    }

    /// Cancels the background fetch of the current speech model and waits
    /// for it to stop: the user's delete wins over it. Any other download
    /// is left alone, and the delete refuses it.
    fn stop_upgrade(&self) -> Result<(), String> {
        match self.download_slot().as_ref() {
            Some(operation) if self.upgrading.load(Ordering::SeqCst) => {
                operation.cancel();
            }
            _ => return Ok(()),
        }
        wait_until_stopped(|| self.download_slot().is_none())
    }

    /// The state stays as it is: a failure is logged, and the next launch
    /// tries again.
    async fn fetch_optional(&self, operation: &ProcessingOperation) {
        let optional: Vec<&'static Source> = self.sources.iter().filter(|s| s.optional).collect();
        if optional.is_empty() {
            return;
        }
        let id = manifest::id(optional.iter().copied());
        let marker = self.dir.join(OPTIONAL_MARKER);
        if std::fs::read_to_string(&marker).is_ok_and(|held| held == id) {
            return;
        }
        let dir = self.dir.clone();
        let fetched = async {
            let missing =
                tauri::async_runtime::spawn_blocking(move || missing_files(&dir, optional))
                    .await
                    .map_err(|_| Stopped::Failed(DownloadFailure::Disk))??;
            let client = download::client();
            let fetch = Fetch {
                client: &client,
                operation,
                stall: download::STALL_TIMEOUT,
            };
            for (source, file) in &missing {
                let url = source.url(&self.base_url, file);
                fetch
                    .file(&url, &self.path_of(source, file), file, &mut |_| {})
                    .await?;
            }
            // Core ML compiles a new model on its first load, about 12 s for
            // the CTC model: done here, the first dictation does not wait.
            self.prepare(operation).await?;
            std::fs::write(&marker, &id)?;
            // Only an earlier Windows build made a retired folder.
            if cfg!(target_os = "windows") {
                self.remove_retired();
            }
            Ok::<_, Stopped>(())
        };
        if let Err(Stopped::Failed(reason)) = fetched.await {
            log::warn!("Optional local model files not fetched: {reason:?}");
        }
    }

    /// Fetches what the required sources lack, then prepares them. `show`
    /// gets the states it goes through.
    async fn fetch(
        &self,
        operation: &ProcessingOperation,
        earlier: bool,
        show: &(dyn Fn(LocalModelState) + Sync),
    ) -> Result<(), Stopped> {
        std::fs::create_dir_all(&self.dir)?;
        let (dir, sources) = (self.dir.clone(), self.required());
        let missing = tauri::async_runtime::spawn_blocking(move || missing_files(&dir, sources))
            .await
            .map_err(|_| Stopped::Failed(DownloadFailure::Disk))??;
        // The check removed the wrong files: the folder is no longer
        // complete, so whether to download them is the user's call.
        if earlier && !missing.is_empty() {
            match std::fs::remove_file(self.dir.join(READY_MARKER)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        if operation.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        let total = manifest::total_bytes(self.required());
        let mut done = total - missing.iter().map(|(_, file)| file.size).sum::<u64>();
        let remaining: u64 = missing
            .iter()
            .map(|(source, file)| file.size - self.partial_bytes(source, file))
            .sum();
        if remaining > 0 {
            let needed = remaining + remaining / 10;
            if let Some(free) = self.host.free_bytes(&self.dir) {
                if free < needed {
                    return Err(Stopped::Failed(DownloadFailure::NotEnoughSpace {
                        needed_bytes: needed,
                        free_bytes: free,
                    }));
                }
            }
        }
        if !missing.is_empty() {
            log::info!("Downloading {} local model file(s)", missing.len());
            show(LocalModelState::Downloading {
                done_bytes: done,
                total_bytes: total,
            });
        }
        let client = download::client();
        let fetch = Fetch {
            client: &client,
            operation,
            stall: download::STALL_TIMEOUT,
        };
        let mut last_sent = Instant::now();
        for (source, file) in &missing {
            let before = done;
            fetch
                .file(
                    &source.url(&self.base_url, file),
                    &self.path_of(source, file),
                    file,
                    &mut |bytes| {
                        if last_sent.elapsed() >= PROGRESS_EVERY {
                            last_sent = Instant::now();
                            show(LocalModelState::Downloading {
                                done_bytes: before + bytes,
                                total_bytes: total,
                            });
                        }
                    },
                )
                .await?;
            done += file.size;
        }
        for source in self.required().filter(|s| s.fluid_revision_marker) {
            std::fs::write(
                self.dir.join(source.folder).join(FLUID_REVISION_MARKER),
                format!("{}\n", source.commit),
            )?;
        }
        // Models an earlier version checked and compiled need no new load.
        if !(earlier && missing.is_empty()) {
            show(LocalModelState::Preparing);
            self.prepare(operation).await?;
        }
        if operation.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        let publish = if self.upgrading.load(Ordering::SeqCst) {
            Some(self.wait_to_switch(operation).await?)
        } else {
            None
        };
        self.publish_ready()?;
        drop(publish);
        self.remove_previous();
        Ok(())
    }

    /// One route and all the pieces it admits must use the same language
    /// table. An upgrade may fetch and probe its new weights meanwhile.
    pub(crate) async fn pin_recognizer(&self) -> tokio::sync::OwnedRwLockReadGuard<()> {
        self.recognizer.clone().read_owned().await
    }

    /// Recording startup cannot wait for a disk write. If publication is
    /// already in progress, the complete clip can still run at release.
    pub(crate) fn try_pin_recognizer(&self) -> Option<tokio::sync::OwnedRwLockReadGuard<()>> {
        self.recognizer.clone().try_read_owned().ok()
    }

    async fn wait_to_switch(
        &self,
        operation: &ProcessingOperation,
    ) -> Result<tokio::sync::RwLockWriteGuard<'_, ()>, Stopped> {
        // Never queue a writer ahead of readers. A recording takes another
        // read guard at release, and a long meeting must not stall dictation.
        loop {
            if operation.is_cancelled() {
                return Err(Stopped::Cancelled);
            }
            if let Ok(guard) = self.recognizer.try_write() {
                return Ok(guard);
            }
            tokio::select! {
                () = operation.cancelled() => return Err(Stopped::Cancelled),
                () = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }
    }

    fn publish_ready(&self) -> std::io::Result<()> {
        // Commit the directory entry too, before retiring any older files.
        crate::durable::write(
            &self.dir.join(READY_MARKER),
            manifest::id(self.required()).as_bytes(),
        )
    }

    /// Loads the models once, so Core ML compiles them, and records the
    /// macOS build they were compiled for.
    async fn prepare(&self, operation: &ProcessingOperation) -> Result<(), Stopped> {
        match self.host.prepare(self.dir.clone(), operation.clone()).await {
            Prepared::Done => {}
            Prepared::Cancelled => return Err(Stopped::Cancelled),
            Prepared::Failed => return Err(Stopped::Failed(DownloadFailure::PrepareFailed)),
        }
        if let Some(build) = self.host.os_build() {
            std::fs::write(self.dir.join(OS_BUILD_MARKER), build)?;
        }
        Ok(())
    }

    fn path_of(&self, source: &Source, file: &ModelFile) -> PathBuf {
        self.dir.join(source.folder).join(file.path)
    }

    fn partial_bytes(&self, source: &Source, file: &ModelFile) -> u64 {
        std::fs::metadata(download::part_path(&self.path_of(source, file)))
            .map_or(0, |metadata| metadata.len().min(file.size))
    }

    /// Deletes the models. Refused while they download; the current speech
    /// model fetched beside the previous one, and the optional files ready
    /// models are still fetching, are given up. Blocks until those fetches
    /// stop. No download starts until it returns.
    pub fn delete(&self) -> Result<(), String> {
        self.stop_upgrade()?;
        let slot = self.download_slot();
        if slot.is_some() {
            return Err("The models are downloading".to_string());
        }
        self.stop_optional()?;
        self.decline();
        // The markers go first: a delete stopped halfway, by a file the
        // system refuses to remove, leaves models that are not ready and a
        // custom-word model the next download fetches again.
        for marker in [OPTIONAL_MARKER, READY_MARKER] {
            match std::fs::remove_file(self.dir.join(marker)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("Cannot delete the models: {error}")),
            }
        }
        let removed = match std::fs::remove_dir_all(&self.dir) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("Cannot delete the models: {error}")),
        };
        if self.support == AnalysisSupport::Available {
            self.set(LocalModelState::Missing);
        }
        drop(slot);
        removed
    }
}

/// Polls `stopped` until it holds, for at most 10 s.
fn wait_until_stopped(stopped: impl Fn() -> bool) -> Result<(), String> {
    const STOP_WITHIN: Duration = Duration::from_secs(10);
    let started = Instant::now();
    while !stopped() {
        if started.elapsed() > STOP_WITHIN {
            return Err("The models are downloading".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Whether this build's optional sources are in place in the models folder
/// `dir`: their marker is written once they are fetched and prepared. An
/// earlier pin's marker stays while its files are replaced.
pub fn optional_ready(dir: &Path) -> bool {
    optional_in_place(dir, manifest::this_mac())
}

fn optional_in_place(dir: &Path, sources: &[Source]) -> bool {
    let optional = sources.iter().filter(|source| source.optional);
    std::fs::read_to_string(dir.join(OPTIONAL_MARKER)).is_ok_and(|id| id == manifest::id(optional))
}

/// The speech model the models folder `dir` runs: the previous one until
/// the current one is ready beside it.
pub fn asr_in_use(dir: &Path) -> Asr {
    match std::fs::read_to_string(dir.join(READY_MARKER)) {
        Ok(id) => Asr::previous(&id, manifest::uses_nano()).unwrap_or(Asr::Current),
        Err(_) => Asr::Current,
    }
}

/// The size of every file under `dir`, 0 when it is absent.
fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(metadata) if metadata.is_dir() => dir_bytes(&entry.path()),
            Ok(metadata) => metadata.len(),
            Err(_) => 0,
        })
        .sum()
}

/// The files not yet on disk with the right content. A wrong file is
/// removed; partial downloads stay to be resumed.
fn missing_files(
    dir: &Path,
    sources: impl IntoIterator<Item = &'static Source>,
) -> std::io::Result<Vec<(&'static Source, &'static ModelFile)>> {
    let mut missing = Vec::new();
    for source in sources {
        for file in source.files {
            let path = dir.join(source.folder).join(file.path);
            if verify::matches(&path, file)? {
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => log::info!("{} differs from the manifest", file.path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            missing.push((source, file));
        }
    }
    Ok(missing)
}

#[cfg(test)]
pub(crate) mod tests;
