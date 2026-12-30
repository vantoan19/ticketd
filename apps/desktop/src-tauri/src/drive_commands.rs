use super::{BridgeFailure, open_workspace};
use crate::command_dispatch::blocking;
#[tauri::command]
pub fn drive_uploaded_copy_status(
    id: String,
) -> Result<Option<ticketd_core::drive::DriveCopyInspection>, BridgeFailure> {
    let transport = crate::sync_commands::shared_google_transport();
    let provider = ticketd_core::drive::GoogleDriveCopies::new(&PlatformCredentialStore, transport);
    open_workspace()
        .and_then(|w| w.inspect_drive_uploaded_copy(&id, &provider))
        .map_err(BridgeFailure::from)
}
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tauri_plugin_opener::OpenerExt;
use ticketd_core::drive::{
    AttachmentProvider, DriveError, DriveFolder, DriveMetadata, DriveUploadDestination,
    DriveUploadState, validate_drive_upload_destination,
};
use ticketd_core::{
    Attachment,
    drive::{DesktopOAuthClient, GoogleDrive, PickerSession, PlatformCredentialStore},
};

#[derive(Serialize)]
pub struct SelectedUploadFolder {
    destination: DriveUploadDestination,
    folder: DriveFolder,
    /// The Google account the folder was chosen with, when Google names it.
    account: Option<String>,
}

#[tauri::command]
pub fn attachment_upload_destination()
-> Result<ticketd_core::AttachmentUploadDestination, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_upload_destination())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn begin_attachment_upload(
    request_id: String,
    explicit: Option<ticketd_core::AttachmentUploadDestination>,
) -> Result<ticketd_core::AttachmentUploadDestination, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.begin_attachment_upload(&request_id, explicit))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn set_attachment_upload_destination(
    destination: Option<DriveUploadDestination>,
    account: Option<String>,
) -> Result<ticketd_core::AttachmentUploadDestination, BridgeFailure> {
    let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
    match destination {
        None => workspace.set_local_upload_destination(),
        Some(destination) => {
            let transport = crate::sync_commands::shared_google_transport();
            let provider = GoogleDrive::new(
                &destination.connection_id,
                &PlatformCredentialStore,
                transport,
            );
            workspace.set_drive_upload_destination_for(&destination, account.as_deref(), &provider)
        }
    }
    .map_err(BridgeFailure::from)
}

#[tauri::command]
pub async fn select_drive_upload_folder(
    app: tauri::AppHandle,
    operations: tauri::State<'_, DrivePickerOperations>,
    operation_id: String,
) -> Result<SelectedUploadFolder, BridgeFailure> {
    if operation_id.trim().is_empty() || operation_id.len() > 128 {
        return Err("invalid Drive selection operation".into());
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let operations = Arc::clone(&operations.0);
    {
        let mut active = operations
            .lock()
            .map_err(|_| "Drive picker state is unavailable")?;
        if !active.is_empty() {
            return Err("another Drive selection is active; complete or cancel it first".into());
        }
        active.insert(operation_id.clone(), Arc::clone(&cancelled));
    }
    let result = blocking(move || {
        let session = PickerSession::begin_folder(
            DesktopOAuthClient::from_environment().map_err(BridgeFailure::from)?,
            Duration::from_secs(180),
        )
        .map_err(BridgeFailure::from)?;
        app.opener()
            .open_url(session.authorization_url(), None::<&str>)
            .map_err(|_| {
                "could not open the system browser for Drive folder selection".to_owned()
            })?;
        let transport = crate::sync_commands::shared_google_transport();
        let selection = session
            .finish(transport, &PlatformCredentialStore, &cancelled)
            .map_err(BridgeFailure::from)?;
        let [folder_id] = selection.file_ids.as_slice() else {
            return Err("choose exactly one writable Drive folder".into());
        };
        let destination = DriveUploadDestination {
            connection_id: selection.connection_id.clone(),
            folder_id: folder_id.clone(),
            resource_key: None,
        };
        let provider = GoogleDrive::new(
            &selection.connection_id,
            &PlatformCredentialStore,
            transport,
        );
        let folder = validate_drive_upload_destination(&destination, &provider)
            .map_err(BridgeFailure::from)?;
        Ok(SelectedUploadFolder {
            destination,
            folder,
            account: selection.account,
        })
    })
    .await
    .map_err(|_| "Drive folder selection could not finish".to_owned());
    operations
        .lock()
        .map_err(|_| "Drive picker state is unavailable")?
        .remove(&operation_id);
    result?
}

#[derive(Serialize)]
pub struct UploadStatus {
    state: DriveUploadState,
    attachment: Option<Attachment>,
}
#[tauri::command]
pub fn open_drive_upload(app: tauri::AppHandle, request_id: String) -> Result<(), BridgeFailure> {
    let url = open_workspace()
        .and_then(|w| w.drive_upload_open_url(&request_id))
        .map_err(BridgeFailure::from)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| "Could not open this upload in Drive".into())
}
#[tauri::command]
pub async fn check_drive_upload(request_id: String) -> Result<UploadStatus, BridgeFailure> {
    blocking(move || {
        let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
        let operation = workspace
            .drive_upload(&request_id)
            .map_err(BridgeFailure::from)?;
        let transport = crate::sync_commands::shared_google_transport();
        let provider = GoogleDrive::new(
            &operation.request.destination.connection_id,
            &PlatformCredentialStore,
            transport,
        );
        let operation = workspace
            .check_drive_upload(&request_id, &provider)
            .map_err(BridgeFailure::from)?;
        let attachment = if operation.state == DriveUploadState::Completed {
            Some(
                workspace
                    .attachment(&operation.attachment_id)
                    .map_err(BridgeFailure::from)?,
            )
        } else {
            None
        };
        Ok(UploadStatus {
            state: operation.state,
            attachment,
        })
    })
    .await
    .map_err(|_| "Drive upload status could not finish".to_owned())?
}

#[derive(Default)]
pub struct DrivePickerOperations(pub Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>);

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct DriveConfiguration {
    configured: bool,
    message: String,
}

#[tauri::command]
pub fn drive_reference(id: String) -> Result<ticketd_core::drive::DriveReference, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.drive_reference(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub async fn check_drive_reference(
    id: String,
) -> Result<ticketd_core::drive::DriveAccess, BridgeFailure> {
    blocking(move || {
        let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
        let reference = workspace
            .drive_reference(&id)
            .map_err(BridgeFailure::from)?;
        let transport = crate::sync_commands::shared_google_transport();
        let provider = GoogleDrive::new(
            &reference.connection_id,
            &PlatformCredentialStore,
            transport,
        );
        workspace
            .check_drive_reference(&id, &provider)
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(|_| "Drive access check could not finish".to_owned())?
}

#[tauri::command]
pub async fn recover_drive_reference(
    app: tauri::AppHandle,
    operations: tauri::State<'_, DrivePickerOperations>,
    id: String,
    operation_id: String,
) -> Result<ticketd_core::drive::DriveAccess, BridgeFailure> {
    if operation_id.trim().is_empty() || operation_id.len() > 128 {
        return Err("invalid Drive selection operation".into());
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let operations = Arc::clone(&operations.0);
    {
        let mut active = operations
            .lock()
            .map_err(|_| "Drive picker state is unavailable")?;
        if !active.is_empty() {
            return Err("another Drive selection is active; complete or cancel it first".into());
        }
        active.insert(operation_id.clone(), Arc::clone(&cancelled));
    }
    let result = blocking(move || {
        let workspace = open_workspace().map_err(BridgeFailure::from)?;
        let session = workspace
            .begin_drive_reference_recovery(
                &id,
                DesktopOAuthClient::from_environment().map_err(BridgeFailure::from)?,
                Duration::from_secs(180),
            )
            .map_err(BridgeFailure::from)?;
        drop(workspace);
        app.opener()
            .open_url(session.authorization_url(), None::<&str>)
            .map_err(|_| "could not open the system browser for Drive recovery".to_owned())?;
        let transport = crate::sync_commands::shared_google_transport();
        let selection = session
            .finish(transport, &PlatformCredentialStore, &cancelled)
            .map_err(BridgeFailure::from)?;
        let provider = GoogleDrive::new(
            &selection.connection_id,
            &PlatformCredentialStore,
            transport,
        );
        let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
        workspace
            .recover_drive_reference(&id, &selection, &provider)
            .map(|reference| ticketd_core::drive::DriveAccess {
                reference,
                failure: None,
            })
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(|_| "Drive recovery could not finish".to_owned());
    operations
        .lock()
        .map_err(|_| "Drive picker state is unavailable")?
        .remove(&operation_id);
    result?
}
#[tauri::command]
pub fn drive_configuration() -> DriveConfiguration {
    match DesktopOAuthClient::from_environment() {
        Ok(_) => DriveConfiguration {
            configured: true,
            message: "Ready to select files in your system browser".into(),
        },
        Err(error) => DriveConfiguration {
            configured: false,
            message: error.to_string(),
        },
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct DriveFiles {
    files: Vec<Attachment>,
    failures: Vec<String>,
}

const DRIVE_METADATA_CONCURRENCY: usize = 4;

struct PrefetchedDriveMetadata(Result<DriveMetadata, DriveError>);

impl AttachmentProvider for PrefetchedDriveMetadata {
    fn metadata(
        &self,
        _file_id: &str,
        _resource_key: Option<&str>,
    ) -> Result<DriveMetadata, DriveError> {
        self.0.clone()
    }
}

fn fetch_drive_metadata_bounded<P: AttachmentProvider + Sync>(
    file_ids: &[String],
    provider: &P,
    cancelled: &AtomicBool,
) -> Vec<Option<Result<DriveMetadata, DriveError>>> {
    let total = file_ids.len();
    if total == 0 {
        return Vec::new();
    }
    if total == 1 {
        if cancelled.load(Ordering::SeqCst) {
            return vec![None];
        }
        return vec![Some(provider.metadata(&file_ids[0], None))];
    }
    let next_index = AtomicUsize::new(0);
    type MetadataSlot = Mutex<Option<Result<DriveMetadata, DriveError>>>;
    let slots: Vec<MetadataSlot> = (0..total).map(|_| Mutex::new(None)).collect();
    let workers = total.min(DRIVE_METADATA_CONCURRENCY);
    let run_worker = || {
        loop {
            if cancelled.load(Ordering::SeqCst) {
                break;
            }
            let index = next_index.fetch_add(1, Ordering::Relaxed);
            if index >= total {
                break;
            }
            let fetched = provider.metadata(&file_ids[index], None);
            *slots[index].lock().unwrap_or_else(PoisonError::into_inner) = Some(fetched);
        }
    };
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            handles.push(scope.spawn(run_worker));
        }
        run_worker();
        for handle in handles {
            let _ = handle.join();
        }
    });
    slots
        .into_iter()
        .map(|slot| slot.into_inner().unwrap_or_else(PoisonError::into_inner))
        .collect()
}

#[tauri::command]
pub async fn select_drive_files(
    app: tauri::AppHandle,
    operations: tauri::State<'_, DrivePickerOperations>,
    operation_id: String,
) -> Result<DriveFiles, BridgeFailure> {
    if operation_id.trim().is_empty() || operation_id.len() > 128 {
        return Err("invalid Drive selection operation".into());
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let operations = Arc::clone(&operations.0);
    {
        let mut active = operations
            .lock()
            .map_err(|_| "Drive picker state is unavailable")?;
        if !active.is_empty() {
            return Err("another Drive selection is active; complete or cancel it first".into());
        }
        active.insert(operation_id.clone(), Arc::clone(&cancelled));
    }
    let result = blocking(move || {
        let session = PickerSession::begin(
            DesktopOAuthClient::from_environment().map_err(BridgeFailure::from)?,
            Duration::from_secs(180),
        )
        .map_err(BridgeFailure::from)?;
        // The core generated this pinned Google URL. It never crosses the WebView.
        app.opener()
            .open_url(session.authorization_url(), None::<&str>)
            .map_err(|_| "could not open the system browser for Drive selection".to_owned())?;
        let transport = crate::sync_commands::shared_google_transport();
        let selection = session
            .finish(transport, &PlatformCredentialStore, &cancelled)
            .map_err(BridgeFailure::from)?;
        if selection.file_ids.is_empty() || cancelled.load(Ordering::SeqCst) {
            return Ok(DriveFiles {
                files: Vec::new(),
                failures: Vec::new(),
            });
        }
        let provider = GoogleDrive::new(
            &selection.connection_id,
            &PlatformCredentialStore,
            transport,
        );
        // Fetch metadata concurrently with zero WorkspaceGuard held, preserving input order.
        let valid_connection = uuid::Uuid::parse_str(&selection.connection_id).is_ok();
        let prefetched = if valid_connection {
            fetch_drive_metadata_bounded(&selection.file_ids, &provider, &cancelled)
        } else {
            Vec::new()
        };
        let mut workspace = open_workspace().map_err(BridgeFailure::from)?;
        let mut files = Vec::new();
        let mut failures = Vec::new();
        if !valid_connection {
            for id in selection.file_ids {
                if cancelled.load(Ordering::SeqCst) {
                    break;
                }
                if let Err(error) =
                    workspace.reference_drive_file(&selection.connection_id, &id, None, &provider)
                {
                    failures.push(error.to_string());
                }
            }
            return Ok(DriveFiles { files, failures });
        }
        for (id, fetched) in selection.file_ids.into_iter().zip(prefetched) {
            if cancelled.load(Ordering::SeqCst) {
                break;
            }
            let Some(metadata) = fetched else {
                break;
            };
            let cached = PrefetchedDriveMetadata(metadata);
            match workspace.reference_drive_file(&selection.connection_id, &id, None, &cached) {
                Ok(file) => {
                    if !files
                        .iter()
                        .any(|existing: &Attachment| existing.id == file.id)
                    {
                        files.push(file);
                    }
                }
                Err(error) => failures.push(error.to_string()),
            }
        }
        Ok(DriveFiles { files, failures })
    })
    .await
    .map_err(|_| "Drive selection could not finish".to_owned());
    operations
        .lock()
        .map_err(|_| "Drive picker state is unavailable")?
        .remove(&operation_id);
    result?
}

#[tauri::command]
pub fn cancel_drive_selection(
    operations: tauri::State<'_, DrivePickerOperations>,
    operation_id: String,
) -> Result<(), BridgeFailure> {
    if let Some(cancelled) = operations
        .0
        .lock()
        .map_err(|_| "Drive picker state is unavailable")?
        .get(&operation_id)
    {
        cancelled.store(true, Ordering::SeqCst);
    }
    Ok(())
}

command_family![
    drive_configuration: blocking,
    drive_reference: blocking,
    drive_uploaded_copy_status: blocking,
    check_drive_reference,
    recover_drive_reference,
    select_drive_files,
    select_drive_upload_folder,
    attachment_upload_destination: blocking,
    set_attachment_upload_destination: blocking,
    begin_attachment_upload: blocking,
    check_drive_upload,
    open_drive_upload: blocking,
    cancel_drive_selection,
];
