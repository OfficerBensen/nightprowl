//! Shared clipboard over the CLIPRDR static channel (MS-RDPECLIP), text only; added only
//! for connections with "Share clipboard" on (see crate::clipboard).
//!
//! IronRDP calls the backend from inside `ActiveStage::process`, where the stage cannot be
//! used, so the backend only queues `ClipEvent`s; the session loop (rdp/mod.rs) handles
//! them with `Clipboard`, which reads and writes the local clipboard and builds the
//! channel messages. Files and images are not offered or fetched.

use ironrdp::cliprdr::backend::CliprdrBackend;
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
};
use ironrdp::cliprdr::{CliprdrClient, CliprdrSvcMessages};
use ironrdp::core::impl_as_any;
use ironrdp::session::ActiveStage;
use ironrdp::svc::SvcProcessorMessages;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::clipboard::{self, LastText};
use crate::ssh::client::SessionError;

pub enum ClipEvent {
    /// The channel is starting: the client must announce its clipboard's formats.
    Init,
    /// The server's clipboard changed; `text`: it has Unicode text.
    RemoteCopy { text: bool },
    /// The server pastes our clipboard in this format.
    DataRequest(ClipboardFormatId),
    /// The text we asked for; `None` if the server could not provide it or it is too long.
    DataResponse(Option<Zeroizing<String>>),
}

#[derive(Debug)]
pub struct Backend {
    events: mpsc::UnboundedSender<ClipEvent>,
}

impl_as_any!(Backend);

impl Backend {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<ClipEvent>) {
        let (events, rx) = mpsc::unbounded_channel();
        (Backend { events }, rx)
    }

    fn queue(&self, event: ClipEvent) {
        // The receiver lives as long as the session loop.
        let _ = self.events.send(event);
    }
}

impl CliprdrBackend for Backend {
    fn temporary_directory(&self) -> &str {
        // Only used for file copies, which are not offered.
        "."
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {
        self.queue(ClipEvent::Init);
    }

    fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        let text = available_formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT);
        self.queue(ClipEvent::RemoteCopy { text });
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        self.queue(ClipEvent::DataRequest(request.format));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        let text = if response.is_error() || response.data().len() > 2 * clipboard::MAX_TEXT_BYTES {
            None
        } else {
            response
                .to_unicode_string()
                .ok()
                .map(Zeroizing::new)
                .filter(|t| !t.is_empty() && t.len() <= clipboard::MAX_TEXT_BYTES)
        };
        self.queue(ClipEvent::DataResponse(text));
    }

    // File copies are never offered or requested, so these do not happen.
    fn on_file_contents_request(&mut self, _: FileContentsRequest) {}
    fn on_file_contents_response(&mut self, _: FileContentsResponse<'_>) {}
    fn on_lock(&mut self, _: LockDataId) {}
    fn on_unlock(&mut self, _: LockDataId) {}
}

/// The session loop's side of the shared clipboard.
#[derive(Default)]
pub struct Clipboard {
    /// The local text we last announced, served when the server pastes it.
    offered: Option<Zeroizing<String>>,
    last: LastText,
}

type Messages = CliprdrSvcMessages<ironrdp::cliprdr::Client>;

/// Runs `f` on the CLIPRDR channel and encodes its messages for the server (`None`: no
/// messages, or the channel is not there).
fn channel_frame(
    stage: &mut ActiveStage,
    f: impl FnOnce(&mut CliprdrClient) -> ironrdp::pdu::PduResult<Messages>,
) -> Result<Option<Vec<u8>>, SessionError> {
    let Some(cliprdr) = stage.get_svc_processor_mut::<CliprdrClient>() else {
        return Ok(None);
    };
    let messages: Vec<_> = f(cliprdr).map_err(|e| channel_error(&e))?.into();
    if messages.is_empty() {
        return Ok(None);
    }
    stage
        .process_svc_processor_messages(SvcProcessorMessages::<CliprdrClient>::new(messages))
        .map(Some)
        .map_err(|e| SessionError::new("protocol", e.report().to_string()))
}

fn channel_error(e: &ironrdp::pdu::PduError) -> SessionError {
    SessionError::new("protocol", format!("the clipboard channel failed: {e}"))
}

fn text_formats(text: bool) -> Vec<ClipboardFormat> {
    if text {
        vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]
    } else {
        Vec::new()
    }
}

impl Clipboard {
    /// Handles one event from the backend; returns a frame to send to the server.
    pub async fn handle(
        &mut self,
        stage: &mut ActiveStage,
        event: ClipEvent,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        match event {
            ClipEvent::Init => {
                // The first format list also carries our capabilities, so it is sent even
                // when there is no text to offer.
                let text = clipboard::read_text().await;
                let formats = text_formats(text.is_some());
                if let Some(t) = text {
                    self.last.set(t.clone());
                    self.offered = Some(t);
                }
                channel_frame(stage, |c| c.initiate_copy(&formats))
            }
            ClipEvent::RemoteCopy { text: true } => channel_frame(stage, |c| {
                c.initiate_paste(ClipboardFormatId::CF_UNICODETEXT)
            }),
            // Nothing we can take (an image or files): the local clipboard is left alone.
            ClipEvent::RemoteCopy { text: false } => Ok(None),
            ClipEvent::DataRequest(format) => {
                let response = match &self.offered {
                    Some(text) if format == ClipboardFormatId::CF_UNICODETEXT => {
                        FormatDataResponse::new_unicode_string(text)
                    }
                    _ => FormatDataResponse::new_error(),
                };
                channel_frame(stage, |c| c.submit_format_data(response))
            }
            ClipEvent::DataResponse(Some(text)) => {
                let text = clipboard::to_local_newlines(&text);
                self.last.set(text.clone());
                clipboard::write_text(text).await;
                Ok(None)
            }
            ClipEvent::DataResponse(None) => Ok(None),
        }
    }

    /// The desktop got focus: announces the local clipboard's text if it changed.
    pub async fn sync(&mut self, stage: &mut ActiveStage) -> Result<Option<Vec<u8>>, SessionError> {
        let ready = stage
            .get_svc_processor_mut::<CliprdrClient>()
            .is_some_and(|c| c.is_ready());
        if !ready {
            return Ok(None);
        }
        let Some(text) = clipboard::read_text().await else {
            return Ok(None);
        };
        let Some(new) = self.last.take_if_new(text) else {
            return Ok(None);
        };
        self.offered = Some(Zeroizing::new(new.to_owned()));
        channel_frame(stage, |c| c.initiate_copy(&text_formats(true)))
    }
}
