//! RDP smart-card redirection (MS-RDPESC) on PC/SC, so the remote Windows session sees
//! the local reader and can sign in with the card. One backend for every platform:
//! WinSCard on Windows, PCSC.framework on macOS, pcsc-lite on Linux.
//!
//! The server's calls arrive as decoded `ScardCall`s on the RDPDR channel. Quick context
//! calls are answered at once. Calls that can block on the reader run on threads and
//! complete later through `poll_deferred_messages`: each connected card has its own
//! thread (which also holds transactions open between BeginTransaction and
//! EndTransaction), and each GetStatusChange waits on its own PC/SC context so a Cancel
//! can interrupt it.
//!
//! APDUs (which carry the PIN the user types on the remote sign-in screen) are forwarded
//! only; they are never logged or stored.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use ironrdp::core::impl_as_any;
use ironrdp::pdu::PduResult;
use ironrdp::pdu::utils::{CharacterSet, encoded_multistring_len};
use ironrdp::rdpdr::RdpdrBackend;
use ironrdp::rdpdr::pdu::RdpdrPdu;
use ironrdp::rdpdr::pdu::efs::{
    DeviceControlRequest, DeviceControlResponse, NtStatus, ServerDeviceAnnounceResponse,
    ServerDriveIoRequest,
};
use ironrdp::rdpdr::pdu::esc::{
    self, CardProtocol, CardState, CardStateFlags, ConnectCall, ConnectReturn, ContextCall,
    ControlCall, ControlReturn, EstablishContextCall, EstablishContextReturn, GetAttribCall,
    GetAttribReturn, GetDeviceTypeIdReturn, GetReaderIconReturn, GetStatusChangeCall,
    GetStatusChangeReturn, GetTransmitCountReturn, HCardAndDispositionCall, ListReaderGroupsCall,
    ListReadersCall, ListReadersReturn, LocateCardsAtrMask, LongReturn, ReadCacheReturn,
    ReaderState, ReaderStateCommonCall, ReconnectCall, ReconnectReturn, ReturnCode, ScardCall,
    ScardContext, ScardHandle, ScardIoCtlCode, Scope, StateCall, StateReturn, StatusCall,
    StatusReturn, TransmitCall, TransmitReturn, rpce,
};
use ironrdp::svc::SvcMessage;
use tokio::sync::Notify;

/// Device ID of the redirected smart-card device in the RDPDR device list.
pub const DEVICE_ID: u32 = 1;

/// MS-RDPESC limits for buffers returned to the server.
const MAX_RECV: u32 = 66_560;
const MAX_ATTR: u32 = 65_536;
const MAX_ATR: usize = 32;
/// The server's "allocate it for me" length.
const SCARD_AUTOALLOCATE: u32 = 0xFFFF_FFFF;
/// Bounds on what the server can make us hold open.
const MAX_CONTEXTS: usize = 64;
const MAX_CARDS: usize = 32;
const MAX_WAITS: usize = 32;
/// SCARD_READER_TYPE_USB: what Windows reports for a typical CCID reader.
const READER_TYPE_USB: u32 = 0x20;
const DEFAULT_GROUP: &str = "SCard$DefaultReaders";

type Req = DeviceControlRequest<ScardIoCtlCode>;

/// Results of deferred calls, drained by `poll_deferred_messages`.
#[derive(Default)]
struct Completions {
    items: Mutex<Vec<Outcome>>,
    wake: Arc<Notify>,
}

impl Completions {
    fn push(&self, outcome: Outcome) {
        match self.items.lock() {
            Ok(mut v) => v.push(outcome),
            Err(p) => p.into_inner().push(outcome),
        }
        self.wake.notify_one();
    }

    fn take(&self) -> Vec<Outcome> {
        match self.items.lock() {
            Ok(mut v) => std::mem::take(&mut *v),
            Err(p) => std::mem::take(&mut *p.into_inner()),
        }
    }
}

enum Outcome {
    Message(SvcMessage),
    /// A wait finished; forget its cancel handle.
    WaitDone {
        ctx: u32,
        wait: u64,
        msg: SvcMessage,
    },
    /// A connect failed after the card ID was reserved.
    ConnectFailed {
        card: u32,
        msg: SvcMessage,
    },
    /// The card thread disconnected and ended.
    Disconnected {
        card: u32,
        msg: SvcMessage,
    },
}

struct ContextEntry {
    ctx: pcsc::Context,
    /// Contexts of GetStatusChange calls in progress, for Cancel.
    waits: Arc<Mutex<HashMap<u64, pcsc::Context>>>,
}

struct CardEntry {
    ctx: u32,
    tx: mpsc::Sender<CardCmd>,
}

/// The RDPDR backend: smart card only (drives, printers and ports are not redirected).
pub struct PcscBackend {
    contexts: HashMap<u32, ContextEntry>,
    cards: HashMap<u32, CardEntry>,
    next_id: u32,
    next_wait: Arc<AtomicU64>,
    done: Arc<Completions>,
}

impl std::fmt::Debug for PcscBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcscBackend")
            .field("contexts", &self.contexts.len())
            .field("cards", &self.cards.len())
            .finish()
    }
}

impl_as_any!(PcscBackend);

/// Whether the machine has a smart-card reader that PC/SC can see.
pub fn reader_available() -> Result<bool, String> {
    let ctx = pcsc::Context::establish(pcsc::Scope::User)
        .map_err(|e| format!("the smart-card service is not available: {e}"))?;
    match ctx.list_readers_owned() {
        Ok(r) => Ok(!r.is_empty()),
        Err(pcsc::Error::NoReadersAvailable) => Ok(false),
        Err(e) => Err(format!("could not list the smart-card readers: {e}")),
    }
}

impl PcscBackend {
    pub fn new() -> Self {
        PcscBackend {
            contexts: HashMap::new(),
            cards: HashMap::new(),
            next_id: 1,
            next_wait: Arc::new(AtomicU64::new(1)),
            done: Arc::default(),
        }
    }

    /// Signalled whenever a deferred call completes; the session then polls the channel.
    pub fn waker(&self) -> Arc<Notify> {
        self.done.wake.clone()
    }

    fn alloc_id(&mut self) -> u32 {
        loop {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1).max(1);
            if !self.contexts.contains_key(&id) && !self.cards.contains_key(&id) {
                return id;
            }
        }
    }

    fn ctx(&self, c: ScardContext) -> Result<(u32, &ContextEntry), ReturnCode> {
        let id = c.value();
        self.contexts
            .get(&id)
            .map(|e| (id, e))
            .ok_or(ReturnCode::InvalidHandle)
    }

    fn card(&self, h: &ScardHandle) -> Result<&CardEntry, ReturnCode> {
        let entry = self
            .cards
            .get(&h.value())
            .ok_or(ReturnCode::InvalidHandle)?;
        if entry.ctx != h.context().value() {
            return Err(ReturnCode::InvalidHandle);
        }
        Ok(entry)
    }

    /// Sends `op` to the card's thread; replies come through the completions.
    fn to_card(&self, req: Req, handle: &ScardHandle, op: CardOp) -> Vec<SvcMessage> {
        let fail = op.failure();
        match self.card(handle) {
            Ok(entry) => match entry.tx.send(CardCmd { req, op }) {
                Ok(()) => Vec::new(),
                Err(mpsc::SendError(cmd)) => vec![fail(cmd.req, ReturnCode::InvalidHandle)],
            },
            Err(code) => vec![fail(req, code)],
        }
    }

    fn establish_context(&mut self, req: Req, call: &EstablishContextCall) -> SvcMessage {
        if !out_fits(
            &req,
            &EstablishContextReturn::new(ReturnCode::Success, ScardContext::new(0)),
        ) {
            return buffer_too_small(req);
        }
        if self.contexts.len() >= MAX_CONTEXTS {
            return establish_ret(req, ReturnCode::NoMemory, ScardContext::empty());
        }
        let scope = match call.scope {
            Scope::System => pcsc::Scope::System,
            Scope::User | Scope::Terminal => pcsc::Scope::User,
        };
        match pcsc::Context::establish(scope) {
            Ok(ctx) => {
                let id = self.alloc_id();
                self.contexts.insert(
                    id,
                    ContextEntry {
                        ctx,
                        waits: Arc::default(),
                    },
                );
                establish_ret(req, ReturnCode::Success, ScardContext::new(id))
            }
            // MS-RDPESC 2.2.3: every field but the return code is zero on failure.
            Err(e) => establish_ret(req, code(e), ScardContext::empty()),
        }
    }

    fn context_call(&mut self, req: Req, call: &ContextCall) -> SvcMessage {
        let id = match self.ctx(call.context) {
            Ok((id, _)) => id,
            Err(c) => return long_ret(req, c),
        };
        match req.io_control_code {
            ScardIoCtlCode::ReleaseContext => {
                // Dropping a card's sender ends its thread, which disconnects the card.
                self.cards.retain(|_, c| c.ctx != id);
                if let Some(entry) = self.contexts.remove(&id) {
                    cancel_waits(&entry);
                }
                long_ret(req, ReturnCode::Success)
            }
            ScardIoCtlCode::IsValidContext => {
                let r = self.contexts.get(&id).map(|e| e.ctx.is_valid());
                long_ret(req, r.map_or(ReturnCode::InvalidHandle, result_code))
            }
            ScardIoCtlCode::Cancel => {
                if let Some(entry) = self.contexts.get(&id) {
                    cancel_waits(entry);
                    let _ = entry.ctx.cancel();
                }
                long_ret(req, ReturnCode::Success)
            }
            _ => long_ret(req, ReturnCode::UnsupportedFeature),
        }
    }

    fn list_readers(&self, req: Req, call: &ListReadersCall) -> SvcMessage {
        let cs = list_charset(req.io_control_code);
        let readers = self
            .ctx(call.context)
            .and_then(|(_, e)| list_readers(&e.ctx));
        match readers {
            Ok(v) => finish_list(req, call.readers_is_null, call.readers_size, v, cs),
            Err(c) => rpce_ret(req, Box::new(ListReadersReturn::probe(c, 0, cs))),
        }
    }

    fn list_groups(&self, req: Req, call: &ListReaderGroupsCall) -> SvcMessage {
        let cs = list_charset(req.io_control_code);
        match self.ctx(call.context) {
            Ok(_) => finish_list(
                req,
                call.groups_is_null,
                call.groups_size,
                vec![DEFAULT_GROUP.to_owned()],
                cs,
            ),
            Err(c) => rpce_ret(req, Box::new(ListReadersReturn::probe(c, 0, cs))),
        }
    }

    fn get_status_change(&mut self, req: Req, call: GetStatusChangeCall) -> Vec<SvcMessage> {
        let (id, entry) = match self.ctx(call.context) {
            Ok(v) => v,
            Err(c) => return vec![gsc_ret(req, c, Vec::new())],
        };
        let waits = entry.waits.clone();
        let wait_ctx = match pcsc::Context::establish(pcsc::Scope::User) {
            Ok(c) => c,
            Err(e) => return vec![gsc_ret(req, code(e), Vec::new())],
        };
        {
            let mut w = lock(&waits);
            if w.len() >= MAX_WAITS {
                return vec![gsc_ret(req, ReturnCode::NoMemory, Vec::new())];
            }
            let wait = self.next_wait.fetch_add(1, Ordering::Relaxed);
            w.insert(wait, wait_ctx.clone());
            drop(w);
            let done = self.done.clone();
            let spawned = std::thread::Builder::new()
                .name("nightprowl-scard-wait".into())
                .spawn(move || {
                    let timeout = (call.timeout != u32::MAX)
                        .then(|| Duration::from_millis(u64::from(call.timeout)));
                    let (rc, states) = status_change(&wait_ctx, &call.states, timeout);
                    done.push(Outcome::WaitDone {
                        ctx: id,
                        wait,
                        msg: gsc_ret(req, rc, states),
                    });
                });
            if spawned.is_err() {
                lock(&waits).remove(&wait);
                return Vec::new();
            }
        }
        Vec::new()
    }

    /// LocateCardsByATR: the readers' current state, with ATRMATCH where a mask matches.
    fn locate_by_atr(
        &self,
        req: Req,
        context: ScardContext,
        masks: &[LocateCardsAtrMask],
        states: &[ReaderState],
    ) -> SvcMessage {
        let entry = match self.ctx(context) {
            Ok((_, e)) => e,
            Err(c) => return gsc_ret(req, c, Vec::new()),
        };
        let (rc, mut out) = status_change(&entry.ctx, states, Some(Duration::ZERO));
        if !matches!(rc, ReturnCode::Success | ReturnCode::Timeout) {
            return gsc_ret(req, rc, Vec::new());
        }
        for s in &mut out {
            let atr = &s.atr[..usize::try_from(s.atr_length).unwrap_or(0).min(36)];
            if masks.iter().any(|m| atr_matches(atr, m)) {
                s.event_state |= CardStateFlags::SCARD_STATE_ATRMATCH;
            }
        }
        gsc_ret(req, ReturnCode::Success, out)
    }

    fn connect(&mut self, req: Req, call: ConnectCall) -> Vec<SvcMessage> {
        let empty = ConnectReturn::new(
            ReturnCode::Success,
            ScardHandle::new(call.common.context, 0),
            CardProtocol::SCARD_PROTOCOL_UNDEFINED,
        );
        if !out_fits(&req, &empty) {
            return vec![buffer_too_small(req)];
        }
        let (ctx_id, ctx) = match self.ctx(call.common.context) {
            Ok((id, e)) => (id, e.ctx.clone()),
            Err(c) => return vec![connect_failed(req, c)],
        };
        if self.cards.len() >= MAX_CARDS {
            return vec![connect_failed(req, ReturnCode::NoMemory)];
        }
        let Ok(reader) = CString::new(call.reader.clone()) else {
            return vec![connect_failed(req, ReturnCode::InvalidParameter)];
        };
        let card_id = self.alloc_id();
        let (tx, rx) = mpsc::channel();
        self.cards.insert(card_id, CardEntry { ctx: ctx_id, tx });
        let done = self.done.clone();
        let context = call.common.context;
        let share = share_mode(call.common.share_mode);
        let protocols = protocols(call.common.preferred_protocols);
        let spawned = std::thread::Builder::new()
            .name("nightprowl-scard-card".into())
            .spawn(move || {
                let card = match ctx.connect(&reader, share, protocols) {
                    Ok(c) => c,
                    Err(e) => {
                        done.push(Outcome::ConnectFailed {
                            card: card_id,
                            msg: connect_failed(req, code(e)),
                        });
                        return;
                    }
                };
                let proto = active_protocol(&card);
                done.push(Outcome::Message(rpce_ret(
                    req,
                    Box::new(ConnectReturn::new(
                        ReturnCode::Success,
                        ScardHandle::new(context, card_id),
                        proto,
                    )),
                )));
                CardThread {
                    id: card_id,
                    direct: share == pcsc::ShareMode::Direct,
                    transmits: 0,
                    done,
                }
                .run(card, &rx);
            });
        if spawned.is_err() {
            self.cards.remove(&card_id);
            return Vec::new();
        }
        Vec::new()
    }
}

impl RdpdrBackend for PcscBackend {
    fn reset(&mut self) -> PduResult<()> {
        // A new RDPDR sequence: drop every handle of the previous one.
        self.cards.clear();
        for entry in self.contexts.values() {
            cancel_waits(entry);
        }
        self.contexts.clear();
        let _ = self.done.take();
        Ok(())
    }

    fn handle_server_device_announce_response(
        &mut self,
        pdu: ServerDeviceAnnounceResponse,
    ) -> PduResult<()> {
        tracing::info!(device = pdu.device_id, result = ?pdu.result_code, "rdp smart-card device announced");
        Ok(())
    }

    fn handle_scard_call(&mut self, req: Req, call: ScardCall) -> PduResult<Vec<SvcMessage>> {
        if req.io_control_code == ScardIoCtlCode::ReleaseTartedEvent {
            return Ok(vec![long_ret(req, ReturnCode::Success)]);
        }
        Ok(match call {
            // PC/SC is up whenever we can answer at all.
            ScardCall::AccessStartedEventCall(_) => vec![long_ret(req, ReturnCode::Success)],
            ScardCall::EstablishContextCall(c) => vec![self.establish_context(req, &c)],
            ScardCall::ContextCall(c) => vec![self.context_call(req, &c)],
            ScardCall::ListReadersCall(c) => vec![self.list_readers(req, &c)],
            ScardCall::ListReaderGroupsCall(c) => vec![self.list_groups(req, &c)],
            ScardCall::GetStatusChangeCall(c) => self.get_status_change(req, c),
            ScardCall::LocateCardsByAtrCall(c) => {
                vec![self.locate_by_atr(req, c.context, &c.atr_masks, &c.states)]
            }
            // No card database here: report the readers' state without ATR matches.
            ScardCall::LocateCardsCall(c) => {
                vec![self.locate_by_atr(req, c.context, &[], &c.states)]
            }
            ScardCall::ConnectCall(c) => self.connect(req, c),
            ScardCall::ReconnectCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::Reconnect(c))
            }
            ScardCall::HCardAndDispositionCall(c) => {
                let h = c.handle;
                let op = match req.io_control_code {
                    ScardIoCtlCode::BeginTransaction => CardOp::Begin,
                    ScardIoCtlCode::EndTransaction => CardOp::End(c),
                    ScardIoCtlCode::Disconnect => CardOp::Disconnect(c),
                    _ => return Ok(vec![long_ret(req, ReturnCode::UnsupportedFeature)]),
                };
                self.to_card(req, &h, op)
            }
            ScardCall::TransmitCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::Transmit(c))
            }
            ScardCall::StatusCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::Status(c))
            }
            ScardCall::StateCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::State(c))
            }
            ScardCall::ControlCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::Control(c))
            }
            ScardCall::GetAttribCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::GetAttrib(c))
            }
            ScardCall::GetTransmitCountCall(c) => {
                let h = c.handle;
                self.to_card(req, &h, CardOp::TransmitCount)
            }
            ScardCall::SetAttribCall(_) => vec![long_ret(req, ReturnCode::UnsupportedFeature)],
            ScardCall::GetDeviceTypeIdCall(c) => {
                let rc = self.ctx(c.context).err().unwrap_or(ReturnCode::Success);
                let ty = if rc == ReturnCode::Success {
                    READER_TYPE_USB
                } else {
                    0
                };
                vec![rpce_ret(req, Box::new(GetDeviceTypeIdReturn::new(rc, ty)))]
            }
            // The card cache is optional (MS-RDPESC 3.1.4.39); Windows falls back to the card.
            ScardCall::ReadCacheCall(_) => vec![rpce_ret(
                req,
                Box::new(ReadCacheReturn::data_probe(
                    ReturnCode::CacheItemNotFound,
                    0,
                )),
            )],
            ScardCall::WriteCacheCall(_) => vec![long_ret(req, ReturnCode::Success)],
            ScardCall::GetReaderIconCall(_) => vec![rpce_ret(
                req,
                Box::new(GetReaderIconReturn::new(ReturnCode::Success, Vec::new())),
            )],
            // Reader and group administration is not offered to the server.
            ScardCall::ContextAndStringCall(_) | ScardCall::ContextAndTwoStringCall(_) => {
                vec![long_ret(req, ReturnCode::UnsupportedFeature)]
            }
            ScardCall::Unsupported => vec![SvcMessage::from(RdpdrPdu::DeviceControlResponse(
                ScardCall::Unsupported.error_response(req, ReturnCode::UnsupportedFeature),
            ))],
        })
    }

    fn handle_drive_io_request(
        &mut self,
        _req: ServerDriveIoRequest,
    ) -> PduResult<Vec<SvcMessage>> {
        Err(ironrdp::pdu::pdu_other_err!("drives are not redirected"))
    }

    fn poll_deferred_messages(&mut self) -> PduResult<Vec<SvcMessage>> {
        let mut out = Vec::new();
        for outcome in self.done.take() {
            match outcome {
                Outcome::Message(m) => out.push(m),
                Outcome::WaitDone { ctx, wait, msg } => {
                    if let Some(e) = self.contexts.get(&ctx) {
                        lock(&e.waits).remove(&wait);
                    }
                    out.push(msg);
                }
                Outcome::ConnectFailed { card, msg } | Outcome::Disconnected { card, msg } => {
                    self.cards.remove(&card);
                    out.push(msg);
                }
            }
        }
        Ok(out)
    }
}

impl Drop for PcscBackend {
    fn drop(&mut self) {
        for entry in self.contexts.values() {
            cancel_waits(entry);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn cancel_waits(entry: &ContextEntry) {
    for ctx in lock(&entry.waits).values() {
        let _ = ctx.cancel();
    }
}

// ---- the card thread ----------------------------------------------------------------

enum CardOp {
    Transmit(TransmitCall),
    Status(StatusCall),
    State(StateCall),
    Control(ControlCall),
    GetAttrib(GetAttribCall),
    TransmitCount,
    Reconnect(ReconnectCall),
    Begin,
    End(HCardAndDispositionCall),
    Disconnect(HCardAndDispositionCall),
}

type FailFn = fn(Req, ReturnCode) -> SvcMessage;

impl CardOp {
    /// The reply for this call when it cannot run at all.
    fn failure(&self) -> FailFn {
        match self {
            CardOp::Transmit(_) => |r, c| xmit_ret(r, c, None, 0),
            CardOp::Status(_) => |r, c| {
                let cs = status_charset(r.io_control_code);
                status_err(r, c, cs)
            },
            CardOp::State(_) => state_err,
            CardOp::Control(_) => |r, c| control_ret(r, c, None, 0),
            CardOp::GetAttrib(_) => |r, c| attrib_ret(r, c, None, 0),
            CardOp::TransmitCount => {
                |r, c| rpce_ret(r, Box::new(GetTransmitCountReturn::new(c, 0)))
            }
            CardOp::Reconnect(_) => {
                |r, c| reconnect_ret(r, c, CardProtocol::SCARD_PROTOCOL_UNDEFINED)
            }
            CardOp::Begin | CardOp::End(_) | CardOp::Disconnect(_) => long_ret,
        }
    }
}

struct CardCmd {
    req: Req,
    op: CardOp,
}

struct CardThread {
    id: u32,
    /// Connected with SCARD_SHARE_DIRECT: no protocol, so no APDUs.
    direct: bool,
    /// For GetTransmitCount, which Windows uses to tell whether its card cache is fresh.
    transmits: u32,
    done: Arc<Completions>,
}

impl CardThread {
    fn reply(&self, msg: SvcMessage) {
        self.done.push(Outcome::Message(msg));
    }

    /// Serves the card until it is disconnected or the backend drops its sender.
    fn run(mut self, mut card: pcsc::Card, rx: &mpsc::Receiver<CardCmd>) {
        while let Ok(cmd) = rx.recv() {
            match cmd.op {
                CardOp::Disconnect(c) => {
                    let rc = match card.disconnect(disposition(c.disposition)) {
                        Ok(()) => ReturnCode::Success,
                        Err((_card, e)) => code(e),
                    };
                    self.done.push(Outcome::Disconnected {
                        card: self.id,
                        msg: long_ret(cmd.req, rc),
                    });
                    return;
                }
                CardOp::Reconnect(c) => {
                    let share = share_mode(c.share_mode);
                    let rc = card.reconnect(
                        share,
                        protocols(c.preferred_protocols),
                        disposition(c.initialization),
                    );
                    let msg = match rc {
                        Ok(()) => {
                            self.direct = share == pcsc::ShareMode::Direct;
                            reconnect_ret(cmd.req, ReturnCode::Success, active_protocol(&card))
                        }
                        Err(e) => {
                            reconnect_ret(cmd.req, code(e), CardProtocol::SCARD_PROTOCOL_UNDEFINED)
                        }
                    };
                    self.reply(msg);
                }
                CardOp::Begin => {
                    let pending = match card.transaction() {
                        Ok(tx) => {
                            self.reply(long_ret(cmd.req, ReturnCode::Success));
                            self.in_transaction(tx, rx)
                        }
                        Err(e) => {
                            self.reply(long_ret(cmd.req, code(e)));
                            None
                        }
                    };
                    match pending {
                        // The backend dropped the card.
                        Some(None) => return,
                        // A disconnect ended the transaction; run it now.
                        Some(Some(cmd)) => {
                            if let CardOp::Disconnect(c) = cmd.op {
                                let rc = match card.disconnect(disposition(c.disposition)) {
                                    Ok(()) => ReturnCode::Success,
                                    Err((_card, e)) => code(e),
                                };
                                self.done.push(Outcome::Disconnected {
                                    card: self.id,
                                    msg: long_ret(cmd.req, rc),
                                });
                                return;
                            }
                        }
                        None => {}
                    }
                }
                CardOp::End(_) => self.reply(long_ret(cmd.req, ReturnCode::NotTransacted)),
                op => {
                    let msg = self.serve(&card, cmd.req, op);
                    self.reply(msg);
                }
            }
        }
    }

    /// Runs calls inside a transaction until EndTransaction. Returns None when the
    /// transaction ended normally, `Some(None)` when the backend dropped the card, and
    /// `Some(Some(cmd))` for a Disconnect that must run after the transaction is released.
    fn in_transaction(
        &mut self,
        tx: pcsc::Transaction<'_>,
        rx: &mpsc::Receiver<CardCmd>,
    ) -> Option<Option<CardCmd>> {
        loop {
            // Returning drops `tx`, which ends the transaction with SCARD_LEAVE_CARD.
            let Ok(cmd) = rx.recv() else {
                return Some(None);
            };
            match cmd.op {
                CardOp::End(c) => {
                    let rc = match tx.end(disposition(c.disposition)) {
                        Ok(()) => ReturnCode::Success,
                        Err((_tx, e)) => code(e),
                    };
                    self.reply(long_ret(cmd.req, rc));
                    return None;
                }
                CardOp::Begin => self.reply(long_ret(cmd.req, ReturnCode::Success)),
                CardOp::Disconnect(_) => return Some(Some(cmd)),
                CardOp::Reconnect(_) => {
                    self.reply(reconnect_ret(
                        cmd.req,
                        ReturnCode::SharingViolation,
                        CardProtocol::SCARD_PROTOCOL_UNDEFINED,
                    ));
                }
                op => {
                    let msg = self.serve(&tx, cmd.req, op);
                    self.reply(msg);
                }
            }
        }
    }

    fn serve(&mut self, card: &pcsc::Card, req: Req, op: CardOp) -> SvcMessage {
        match op {
            CardOp::Transmit(c) => self.transmit(card, req, &c),
            CardOp::Status(c) => status(card, req, &c),
            CardOp::State(c) => state(card, req, &c),
            CardOp::Control(c) => control(card, req, &c),
            CardOp::GetAttrib(c) => get_attrib(card, req, &c),
            CardOp::TransmitCount => rpce_ret(
                req,
                Box::new(GetTransmitCountReturn::new(
                    ReturnCode::Success,
                    self.transmits,
                )),
            ),
            CardOp::Reconnect(_) | CardOp::Begin | CardOp::End(_) | CardOp::Disconnect(_) => {
                long_ret(req, ReturnCode::InternalError)
            }
        }
    }

    fn transmit(&mut self, card: &pcsc::Card, req: Req, c: &TransmitCall) -> SvcMessage {
        if self.direct {
            return xmit_ret(req, ReturnCode::InvalidParameter, None, 0);
        }
        self.transmits = self.transmits.wrapping_add(1);
        let cap = if c.recv_buffer_is_null || c.recv_length == SCARD_AUTOALLOCATE {
            MAX_RECV
        } else {
            c.recv_length.min(MAX_RECV)
        };
        let mut buf = vec![0u8; usize::try_from(cap).unwrap_or(0)];
        match card.transmit2(&c.send_buffer, &mut buf) {
            Ok(resp) => {
                let len = u32::try_from(resp.len()).unwrap_or(MAX_RECV);
                if c.recv_buffer_is_null {
                    xmit_ret(req, ReturnCode::Success, None, len)
                } else {
                    let data = resp.to_vec();
                    xmit_ret(req, ReturnCode::Success, Some(data), len)
                }
            }
            Err((e, needed)) => {
                let rc = code(e);
                let need = if rc == ReturnCode::InsufficientBuffer {
                    u32::try_from(needed).unwrap_or(MAX_RECV).min(MAX_RECV)
                } else {
                    0
                };
                xmit_ret(req, rc, None, need)
            }
        }
    }
}

/// Reader names, state, protocol, ATR and ATR length of a connected card.
type CardStatusInfo = (Vec<String>, CardState, CardProtocol, [u8; MAX_ATR], u32);

fn card_status(card: &pcsc::Card) -> Result<CardStatusInfo, ReturnCode> {
    let s = card.status2_owned().map_err(code)?;
    let names = s
        .reader_names()
        .iter()
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    let mut atr = [0u8; MAX_ATR];
    let n = s.atr().len().min(MAX_ATR);
    atr[..n].copy_from_slice(&s.atr()[..n]);
    let len = u32::try_from(n).unwrap_or(0);
    Ok((
        names,
        card_state(s.status()),
        protocol_flags(s.protocol2()),
        atr,
        len,
    ))
}

fn status(card: &pcsc::Card, req: Req, c: &StatusCall) -> SvcMessage {
    let cs = status_charset(req.io_control_code);
    let (names, state, proto, atr, atr_len) = match card_status(card) {
        Ok(v) => v,
        Err(rc) => return status_err(req, rc, cs),
    };
    let need_chars = multi_chars(&names, cs);
    let need_bytes = u32::try_from(encoded_multistring_len(&names, cs)).unwrap_or(u32::MAX);
    let probe = c.reader_names_is_null || c.reader_length == 0;
    if probe || (c.reader_length != SCARD_AUTOALLOCATE && c.reader_length < need_chars) {
        let rc = if probe {
            ReturnCode::Success
        } else {
            ReturnCode::InsufficientBuffer
        };
        return rpce_ret(
            req,
            Box::new(StatusReturn::names_probe(
                rc, need_bytes, state, proto, atr, atr_len, cs,
            )),
        );
    }
    rpce_ret(
        req,
        Box::new(StatusReturn::new(
            ReturnCode::Success,
            names,
            state,
            proto,
            atr,
            atr_len,
            cs,
        )),
    )
}

fn state(card: &pcsc::Card, req: Req, c: &StateCall) -> SvcMessage {
    let (_, state, proto, atr, atr_len) = match card_status(card) {
        Ok(v) => v,
        Err(rc) => return state_err(req, rc),
    };
    if c.atr_is_null || c.atr_length == 0 {
        return rpce_ret(
            req,
            Box::new(StateReturn::atr_probe(
                ReturnCode::Success,
                state,
                proto,
                atr_len,
            )),
        );
    }
    if c.atr_length != SCARD_AUTOALLOCATE && c.atr_length < atr_len {
        return rpce_ret(
            req,
            Box::new(StateReturn::atr_probe(
                ReturnCode::InsufficientBuffer,
                state,
                proto,
                atr_len,
            )),
        );
    }
    let n = usize::try_from(atr_len).unwrap_or(0).min(MAX_ATR);
    rpce_ret(
        req,
        Box::new(StateReturn::new(
            ReturnCode::Success,
            state,
            proto,
            atr[..n].to_vec(),
        )),
    )
}

/// Windows sends SCARD_CTL_CODE(n) = CTL_CODE(FILE_DEVICE_SMARTCARD, n, 0, 0); pcsc-lite
/// numbers the same functions 0x42000000 + n.
fn control_code(code: u32) -> u32 {
    if cfg!(windows) || code >> 16 != 0x31 {
        code
    } else {
        0x4200_0000 + ((code >> 2) & 0xfff)
    }
}

fn control(card: &pcsc::Card, req: Req, c: &ControlCall) -> SvcMessage {
    let cap = if c.out_buffer_is_null {
        MAX_RECV
    } else {
        c.out_buffer_size.min(MAX_RECV)
    };
    let mut out = vec![0u8; usize::try_from(cap).unwrap_or(0)];
    match card.control(widen(control_code(c.control_code)), &c.in_buffer, &mut out) {
        Ok(resp) => {
            let len = u32::try_from(resp.len()).unwrap_or(MAX_RECV);
            if c.out_buffer_is_null {
                control_ret(req, ReturnCode::Success, None, len)
            } else {
                let data = resp.to_vec();
                control_ret(req, ReturnCode::Success, Some(data), len)
            }
        }
        Err(e) => control_ret(req, code(e), None, 0),
    }
}

/// Reader attributes the server may ask for, by their SCARD_ATTR_* number.
const ATTRIBUTES: &[pcsc::Attribute] = &[
    pcsc::Attribute::VendorName,
    pcsc::Attribute::VendorIfdType,
    pcsc::Attribute::VendorIfdVersion,
    pcsc::Attribute::VendorIfdSerialNo,
    pcsc::Attribute::ChannelId,
    pcsc::Attribute::Characteristics,
    pcsc::Attribute::CurrentProtocolType,
    pcsc::Attribute::MaxIfsd,
    pcsc::Attribute::IccPresence,
    pcsc::Attribute::IccInterfaceStatus,
    pcsc::Attribute::AtrString,
    pcsc::Attribute::IccTypePerAtr,
    pcsc::Attribute::DeviceFriendlyName,
    pcsc::Attribute::DeviceSystemName,
];

fn attribute(id: u32) -> Option<pcsc::Attribute> {
    ATTRIBUTES.iter().copied().find(|a| *a as u32 == id)
}

fn get_attrib(card: &pcsc::Card, req: Req, c: &GetAttribCall) -> SvcMessage {
    let Some(attr) = attribute(c.attr_id) else {
        return attrib_ret(req, ReturnCode::UnsupportedFeature, None, 0);
    };
    let value = match card.get_attribute_owned(attr) {
        Ok(v) => v,
        Err(e) => return attrib_ret(req, code(e), None, 0),
    };
    let len = u32::try_from(value.len()).unwrap_or(u32::MAX);
    if len > MAX_ATTR {
        return attrib_ret(req, ReturnCode::NoMemory, None, 0);
    }
    if c.attr_is_null || c.attr_length == 0 {
        return attrib_ret(req, ReturnCode::Success, None, len);
    }
    if c.attr_length != SCARD_AUTOALLOCATE && c.attr_length < len {
        return attrib_ret(req, ReturnCode::InsufficientBuffer, None, len);
    }
    attrib_ret(req, ReturnCode::Success, Some(value), len)
}

// ---- status changes -----------------------------------------------------------------

/// SCardGetStatusChange for the server's reader states. A Timeout returns the states.
fn status_change(
    ctx: &pcsc::Context,
    states: &[ReaderState],
    timeout: Option<Duration>,
) -> (ReturnCode, Vec<ReaderStateCommonCall>) {
    let mut native = Vec::with_capacity(states.len());
    for s in states {
        let Ok(name) = CString::new(s.reader.clone()) else {
            return (ReturnCode::InvalidParameter, Vec::new());
        };
        let current = pcsc::State::from_bits_retain(widen(s.common.current_state.bits()));
        native.push(pcsc::ReaderState::new(name, current));
    }
    let rc = match ctx.get_status_change(timeout, &mut native) {
        Ok(()) => ReturnCode::Success,
        Err(e) => code(e),
    };
    if !matches!(rc, ReturnCode::Success | ReturnCode::Timeout) {
        return (rc, Vec::new());
    }
    let out = native
        .iter()
        .map(|r| {
            let mut atr = [0u8; 36];
            let n = r.atr().len().min(36);
            atr[..n].copy_from_slice(&r.atr()[..n]);
            ReaderStateCommonCall {
                current_state: CardStateFlags::from_bits_retain(dword(r.current_state().bits())),
                event_state: CardStateFlags::from_bits_retain(dword(r.event_state().bits())),
                atr_length: u32::try_from(n).unwrap_or(0),
                atr,
            }
        })
        .collect();
    (rc, out)
}

fn atr_matches(atr: &[u8], mask: &LocateCardsAtrMask) -> bool {
    let len = usize::try_from(mask.atr_length).unwrap_or(0).min(36);
    len > 0
        && atr.len() == len
        && atr
            .iter()
            .zip(mask.atr.iter().zip(mask.mask.iter()))
            .all(|(a, (m, k))| a & k == m & k)
}

fn list_readers(ctx: &pcsc::Context) -> Result<Vec<String>, ReturnCode> {
    match ctx.list_readers_owned() {
        Ok(r) => Ok(r.iter().map(|n| cstr(n)).collect()),
        Err(pcsc::Error::NoReadersAvailable) => Ok(Vec::new()),
        Err(e) => Err(code(e)),
    }
}

fn cstr(s: &CStr) -> String {
    s.to_string_lossy().into_owned()
}

// ---- conversions --------------------------------------------------------------------

/// PC/SC numbers are DWORDs: 32 bits on Windows and macOS, `unsigned long` on Linux.
fn dword<T: TryInto<u32>>(v: T) -> u32 {
    v.try_into().unwrap_or(u32::MAX)
}

/// A u32 as a PC/SC DWORD (generic so it compiles where DWORD is u32 and where it is u64).
fn widen<T: From<u32>>(v: u32) -> T {
    T::from(v)
}

fn share_mode(v: u32) -> pcsc::ShareMode {
    match v {
        1 => pcsc::ShareMode::Exclusive,
        3 => pcsc::ShareMode::Direct,
        _ => pcsc::ShareMode::Shared,
    }
}

fn disposition(v: u32) -> pcsc::Disposition {
    match v {
        1 => pcsc::Disposition::ResetCard,
        2 => pcsc::Disposition::UnpowerCard,
        3 => pcsc::Disposition::EjectCard,
        _ => pcsc::Disposition::LeaveCard,
    }
}

fn protocols(p: CardProtocol) -> pcsc::Protocols {
    pcsc::Protocols::from_bits_truncate(widen(p.bits()))
}

fn protocol_flags(p: Option<pcsc::Protocol>) -> CardProtocol {
    match p {
        Some(pcsc::Protocol::T0) => CardProtocol::SCARD_PROTOCOL_T0,
        Some(pcsc::Protocol::T1) => CardProtocol::SCARD_PROTOCOL_T1,
        Some(pcsc::Protocol::RAW) => CardProtocol::SCARD_PROTOCOL_RAW,
        None => CardProtocol::SCARD_PROTOCOL_UNDEFINED,
    }
}

fn active_protocol(card: &pcsc::Card) -> CardProtocol {
    card.status2_owned()
        .map_or(CardProtocol::SCARD_PROTOCOL_UNDEFINED, |s| {
            protocol_flags(s.protocol2())
        })
}

fn card_state(s: pcsc::Status) -> CardState {
    use pcsc::Status as S;
    if s.contains(S::SPECIFIC) {
        CardState::SpecificMode
    } else if s.contains(S::NEGOTIABLE) {
        CardState::Negotiable
    } else if s.contains(S::POWERED) {
        CardState::Powered
    } else if s.contains(S::SWALLOWED) {
        CardState::Swallowed
    } else if s.contains(S::PRESENT) {
        CardState::Present
    } else if s.contains(S::ABSENT) {
        CardState::Absent
    } else {
        CardState::Unknown
    }
}

/// Every MS-RDPESC return code, for mapping PC/SC errors by number.
const RETURN_CODES: &[ReturnCode] = {
    use ReturnCode as R;
    &[
        R::Success,
        R::InternalError,
        R::Cancelled,
        R::InvalidHandle,
        R::InvalidParameter,
        R::InvalidTarget,
        R::NoMemory,
        R::WaitedTooLong,
        R::InsufficientBuffer,
        R::UnknownReader,
        R::Timeout,
        R::SharingViolation,
        R::NoSmartcard,
        R::UnknownCard,
        R::CantDispose,
        R::ProtoMismatch,
        R::NotReady,
        R::InvalidValue,
        R::SystemCancelled,
        R::CommError,
        R::UnknownError,
        R::InvalidAtr,
        R::NotTransacted,
        R::ReaderUnavailable,
        R::Shutdown,
        R::PciTooSmall,
        R::IccInstallation,
        R::IccCreateorder,
        R::UnsupportedFeature,
        R::DirNotFound,
        R::FileNotFound,
        R::NoDir,
        R::ReaderUnsupported,
        R::DuplicateReader,
        R::CardUnsupported,
        R::NoService,
        R::ServiceStopped,
        R::Unexpected,
        R::NoFile,
        R::NoAccess,
        R::WriteTooMany,
        R::BadSeek,
        R::InvalidChv,
        R::UnknownResMsg,
        R::NoSuchCertificate,
        R::CertificateUnavailable,
        R::NoReadersAvailable,
        R::CommDataLost,
        R::NoKeyContainer,
        R::ServerTooBusy,
        R::PinCacheExpired,
        R::NoPinCache,
        R::ReadOnlyCard,
        R::UnsupportedCard,
        R::UnresponsiveCard,
        R::UnpoweredCard,
        R::ResetCard,
        R::RemovedCard,
        R::SecurityViolation,
        R::WrongChv,
        R::ChvBlocked,
        R::Eof,
        R::CancelledByUser,
        R::CardNotAuthenticated,
        R::CacheItemNotFound,
        R::CacheItemStale,
        R::CacheItemTooBig,
    ]
};

fn code_from_u32(raw: u32) -> ReturnCode {
    RETURN_CODES
        .iter()
        .copied()
        .find(|c| u32::from(*c) == raw)
        .unwrap_or(ReturnCode::UnknownError)
}

fn code(e: pcsc::Error) -> ReturnCode {
    code_from_u32(e as u32)
}

fn result_code(r: Result<(), pcsc::Error>) -> ReturnCode {
    r.map_or_else(code, |()| ReturnCode::Success)
}

// ---- replies ------------------------------------------------------------------------

fn out_fits(req: &Req, output: &dyn rpce::Encode) -> bool {
    output.size() <= usize::try_from(req.output_buffer_length).unwrap_or(usize::MAX)
}

fn buffer_too_small(req: Req) -> SvcMessage {
    SvcMessage::from(RdpdrPdu::DeviceControlResponse(DeviceControlResponse::new(
        req,
        NtStatus::BUFFER_TOO_SMALL,
        None,
    )))
}

fn rpce_ret(req: Req, output: Box<dyn rpce::Encode>) -> SvcMessage {
    SvcMessage::from(RdpdrPdu::DeviceControlResponse(esc::complete_call(
        req, output,
    )))
}

fn long_ret(req: Req, rc: ReturnCode) -> SvcMessage {
    rpce_ret(req, Box::new(LongReturn::new(rc)))
}

fn establish_ret(req: Req, rc: ReturnCode, ctx: ScardContext) -> SvcMessage {
    rpce_ret(req, Box::new(EstablishContextReturn::new(rc, ctx)))
}

fn gsc_ret(req: Req, rc: ReturnCode, states: Vec<ReaderStateCommonCall>) -> SvcMessage {
    rpce_ret(req, Box::new(GetStatusChangeReturn::new(rc, states)))
}

fn connect_failed(req: Req, rc: ReturnCode) -> SvcMessage {
    rpce_ret(
        req,
        Box::new(ConnectReturn::new(
            rc,
            ScardHandle::empty(),
            CardProtocol::SCARD_PROTOCOL_UNDEFINED,
        )),
    )
}

fn reconnect_ret(req: Req, rc: ReturnCode, proto: CardProtocol) -> SvcMessage {
    let proto = if rc == ReturnCode::Success {
        proto
    } else {
        CardProtocol::SCARD_PROTOCOL_UNDEFINED
    };
    rpce_ret(req, Box::new(ReconnectReturn::new(rc, proto)))
}

fn xmit_ret(req: Req, rc: ReturnCode, data: Option<Vec<u8>>, len: u32) -> SvcMessage {
    let pdu = match data {
        Some(buf) => TransmitReturn::new(rc, None, buf),
        None => TransmitReturn::recv_probe(rc, None, len),
    };
    rpce_ret(req, Box::new(pdu))
}

fn control_ret(req: Req, rc: ReturnCode, data: Option<Vec<u8>>, len: u32) -> SvcMessage {
    let pdu = match data {
        Some(buf) => ControlReturn::new(rc, buf),
        None => ControlReturn::out_probe(rc, len),
    };
    rpce_ret(req, Box::new(pdu))
}

fn attrib_ret(req: Req, rc: ReturnCode, data: Option<Vec<u8>>, len: u32) -> SvcMessage {
    let pdu = match data {
        Some(buf) => GetAttribReturn::new(rc, buf),
        None => GetAttribReturn::attr_probe(rc, len),
    };
    rpce_ret(req, Box::new(pdu))
}

fn status_err(req: Req, rc: ReturnCode, cs: CharacterSet) -> SvcMessage {
    rpce_ret(
        req,
        Box::new(StatusReturn::names_probe(
            rc,
            0,
            CardState::Unknown,
            CardProtocol::SCARD_PROTOCOL_UNDEFINED,
            [0; MAX_ATR],
            0,
            cs,
        )),
    )
}

fn state_err(req: Req, rc: ReturnCode) -> SvcMessage {
    rpce_ret(
        req,
        Box::new(StateReturn::atr_probe(
            rc,
            CardState::Unknown,
            CardProtocol::SCARD_PROTOCOL_UNDEFINED,
            0,
        )),
    )
}

fn finish_list(
    req: Req,
    is_null: bool,
    size_chars: u32,
    v: Vec<String>,
    cs: CharacterSet,
) -> SvcMessage {
    let need_chars = multi_chars(&v, cs);
    let need_bytes = u32::try_from(encoded_multistring_len(&v, cs)).unwrap_or(u32::MAX);
    if v.is_empty() {
        return rpce_ret(
            req,
            Box::new(ListReadersReturn::probe(
                ReturnCode::NoReadersAvailable,
                0,
                cs,
            )),
        );
    }
    if is_null || size_chars == 0 {
        return rpce_ret(
            req,
            Box::new(ListReadersReturn::probe(
                ReturnCode::Success,
                need_bytes,
                cs,
            )),
        );
    }
    if size_chars != SCARD_AUTOALLOCATE && size_chars < need_chars {
        return rpce_ret(
            req,
            Box::new(ListReadersReturn::probe(
                ReturnCode::InsufficientBuffer,
                need_bytes,
                cs,
            )),
        );
    }
    rpce_ret(
        req,
        Box::new(ListReadersReturn::new(ReturnCode::Success, v, cs)),
    )
}

fn status_charset(ioctl: ScardIoCtlCode) -> CharacterSet {
    if ioctl == ScardIoCtlCode::StatusA {
        CharacterSet::Ansi
    } else {
        CharacterSet::Unicode
    }
}

fn list_charset(ioctl: ScardIoCtlCode) -> CharacterSet {
    match ioctl {
        ScardIoCtlCode::ListReadersA | ScardIoCtlCode::ListReaderGroupsA => CharacterSet::Ansi,
        _ => CharacterSet::Unicode,
    }
}

/// Characters (not bytes) of a multi-string in `cs`.
fn multi_chars(v: &[String], cs: CharacterSet) -> u32 {
    let bytes = u32::try_from(encoded_multistring_len(v, cs)).unwrap_or(u32::MAX);
    if cs == CharacterSet::Unicode {
        bytes / 2
    } else {
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcsc_errors_map_to_rdpesc_codes() {
        assert_eq!(code(pcsc::Error::NoSmartcard), ReturnCode::NoSmartcard);
        assert_eq!(code(pcsc::Error::Timeout), ReturnCode::Timeout);
        assert_eq!(code(pcsc::Error::RemovedCard), ReturnCode::RemovedCard);
        assert_eq!(
            code(pcsc::Error::NoReadersAvailable),
            ReturnCode::NoReadersAvailable
        );
        assert_eq!(code_from_u32(0x1234), ReturnCode::UnknownError);
        for rc in RETURN_CODES {
            assert_eq!(code_from_u32(u32::from(*rc)), *rc);
        }
    }

    #[test]
    fn windows_control_codes_are_translated_for_pcsc_lite() {
        // SCARD_CTL_CODE(3400) = 0x00313520 on Windows
        let win = (0x31 << 16) | (3400 << 2);
        if cfg!(windows) {
            assert_eq!(control_code(win), win);
        } else {
            assert_eq!(control_code(win), 0x4200_0000 + 3400);
        }
        assert_eq!(control_code(0x4200_0d48), 0x4200_0d48);
    }

    #[test]
    fn atr_masks_compare_masked_bytes() {
        let mut m = LocateCardsAtrMask {
            atr_length: 3,
            atr: [0; 36],
            mask: [0; 36],
        };
        m.atr[..3].copy_from_slice(&[0x3b, 0x80, 0x00]);
        m.mask[..3].copy_from_slice(&[0xff, 0xf0, 0x00]);
        assert!(atr_matches(&[0x3b, 0x8f, 0x42], &m));
        assert!(!atr_matches(&[0x3b, 0x7f, 0x42], &m));
        assert!(!atr_matches(&[0x3b, 0x8f], &m));
    }

    #[test]
    fn card_state_takes_the_most_specific_bit() {
        use pcsc::Status as S;
        assert_eq!(
            card_state(S::PRESENT | S::POWERED | S::SPECIFIC),
            CardState::SpecificMode
        );
        assert_eq!(card_state(S::ABSENT), CardState::Absent);
        assert_eq!(card_state(S::empty()), CardState::Unknown);
    }

    #[test]
    fn handles_are_checked_against_their_context() {
        let mut b = PcscBackend::new();
        let (tx, _rx) = mpsc::channel();
        b.cards.insert(7, CardEntry { ctx: 3, tx });
        assert!(b.card(&ScardHandle::new(ScardContext::new(3), 7)).is_ok());
        assert_eq!(
            b.card(&ScardHandle::new(ScardContext::new(4), 7)).err(),
            Some(ReturnCode::InvalidHandle)
        );
        assert!(b.ctx(ScardContext::new(3)).is_err());
        assert!(b.reset().is_ok());
        assert!(b.cards.is_empty());
    }
}
