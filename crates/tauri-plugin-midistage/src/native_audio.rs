use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use crossbeam_channel::{bounded, Receiver, Sender};
use midistage_core::{
    LoadSummary, MidiStageEngine, PlaybackScore, PlayheadSnapshot, RawMidiPacket,
    RegisteredSoundFontInfo, SampleZoneConfig, SlotMemoryStats,
};
use midistage_winmm::{WinmmDriverStatus, WinmmVirtualBridge};

use crate::error::{
    CapabilityAttempt, NativeAudioStatus, NativeError, NativeMidiInputMessage,
    NativeMidiOutputPacket, NativeMidiPortInfo, NativeMidiStatus,
};
use crate::native_midi::{NativeMidiInputRouter, NativeMidiRouter};

/// Metadata returned when creating an OS-level virtual MIDI input or output port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualMidiCreated {
    pub name: String,
    pub client_name: String,
    pub transport: &'static str,
    pub is_driver_registered: bool,
}

enum AudioCommand {
    LoadMidi {
        bytes: Vec<u8>,
        reply: Sender<Result<LoadSummary, NativeError>>,
    },
    LoadScore {
        score: PlaybackScore,
        reply: Sender<Result<LoadSummary, NativeError>>,
    },
    LoadSoundFontFull {
        bytes: Vec<u8>,
        reply: Sender<Result<usize, NativeError>>,
    },
    ClearSoundFontFull,
    LoadSoundFontSlot {
        bank: u16,
        program: u8,
        bytes: Vec<u8>,
        reply: Sender<Result<(), NativeError>>,
    },
    UnloadSoundFontSlot {
        bank: u16,
        program: u8,
    },
    LoadSampleWavSlot {
        bank: u16,
        program: u8,
        bytes: Vec<u8>,
        config: SampleZoneConfig,
        should_replace_slot: bool,
        reply: Sender<Result<(), NativeError>>,
    },
    LoadSamplePcmSlot {
        bank: u16,
        program: u8,
        pcm_i16: Vec<i16>,
        channels: u16,
        sample_rate: u32,
        config: SampleZoneConfig,
        should_replace_slot: bool,
        reply: Sender<Result<(), NativeError>>,
    },
    UnloadSampleSlot {
        bank: u16,
        program: u8,
    },
    SetSlotBudget {
        max_slot_count: usize,
        max_slot_bytes: usize,
    },
    GetSlotStats {
        reply: Sender<SlotMemoryStats>,
    },
    RegisterSoundFont {
        id: String,
        bytes: Vec<u8>,
        reply: Sender<Result<RegisteredSoundFontInfo, NativeError>>,
    },
    RegisterSampleWav {
        id: String,
        bytes: Vec<u8>,
        config: SampleZoneConfig,
        should_replace: bool,
        reply: Sender<Result<RegisteredSoundFontInfo, NativeError>>,
    },
    RegisterSamplePcm {
        id: String,
        pcm_i16: Vec<i16>,
        channels: u16,
        sample_rate: u32,
        config: SampleZoneConfig,
        should_replace: bool,
        reply: Sender<Result<RegisteredSoundFontInfo, NativeError>>,
    },
    RegisterSynthJson {
        id: String,
        json_bytes: Vec<u8>,
        reply: Sender<Result<RegisteredSoundFontInfo, NativeError>>,
    },
    HasSoundFont {
        id: String,
        reply: Sender<bool>,
    },
    UnregisterSoundFont {
        id: String,
    },
    ListSoundFonts {
        reply: Sender<Vec<RegisteredSoundFontInfo>>,
    },
    Play,
    Pause,
    Stop,
    SeekTick(u64),
    SeekSeconds(f64),
    SeekBarBeat {
        bar: u32,
        beat: u32,
    },
    SetSpeedRatio {
        ratio: f64,
        reply: Sender<Result<(), NativeError>>,
    },
    SetTranspose {
        semitones: i8,
        reply: Sender<Result<(), NativeError>>,
    },
    SetLoopRange {
        range: Option<(u64, u64)>,
        reply: Sender<Result<(), NativeError>>,
    },
    SetTrackMute {
        track_index: usize,
        is_muted: bool,
    },
    SetTrackSolo {
        track_index: usize,
        is_solo: bool,
    },
    SetMetronome {
        is_enabled: bool,
        volume: f32,
    },
    SetEmitExternalMidi(bool),
    SetLocalAudioMuted(bool),
    LiveMidi {
        status: u8,
        data1: u8,
        data2: u8,
    },
    SetLiveSoundFont {
        channel: Option<u8>,
        sound_font_id: Option<String>,
    },
}

enum HostControl {
    SelectDevice {
        generation: u64,
        device_name: Option<String>,
        reply: Sender<Result<NativeAudioStatus, NativeError>>,
    },
    Shutdown,
}

/// Thread-safe (`Send + Sync`) native MIDI playback runtime backed by `cpal` + `midir` + `midistage-core`.
///
/// The `cpal::Stream` lives on a dedicated control thread, while the real-time audio callback drains
/// `AudioCommand` via wait-free `try_recv()` and publishes snapshots via non-blocking `try_lock()`.
pub struct NativeMidiStage {
    audio_cmd_tx: Sender<AudioCommand>,
    host_ctrl_tx: Sender<HostControl>,
    host_thread: Option<JoinHandle<()>>,
    midi_fanout_thread: Option<JoinHandle<()>>,
    midi_fanout_tx: Option<Sender<Vec<RawMidiPacket>>>,
    snapshot: Arc<Mutex<PlayheadSnapshot>>,
    audio_status: Arc<Mutex<NativeAudioStatus>>,
    device_switch_gen: Arc<AtomicU64>,
    midi_router: Mutex<Option<NativeMidiRouter>>,
    midi_in_router: NativeMidiInputRouter,
    midi_out_ui_tx: Arc<Mutex<Option<Sender<Vec<NativeMidiOutputPacket>>>>>,
    winmm_bridge: Arc<Mutex<Option<WinmmVirtualBridge>>>,
    is_winmm_virtual_out_active: Arc<AtomicBool>,
    is_midi_out_port_selected: AtomicBool,
    is_observing_midi_out: AtomicBool,
}

impl NativeMidiStage {
    pub fn start(preferred_device: Option<String>) -> Result<Self, NativeError> {
        let (audio_cmd_tx, audio_cmd_rx) = bounded::<AudioCommand>(256);
        let (host_ctrl_tx, host_ctrl_rx) = bounded::<HostControl>(32);
        let (init_tx, init_rx) = bounded::<Result<NativeAudioStatus, NativeError>>(1);

        let initial_snapshot = MidiStageEngine::new(48_000)?.playhead_snapshot();
        let snapshot = Arc::new(Mutex::new(initial_snapshot));
        let snapshot_for_thread = Arc::clone(&snapshot);

        // Start optional hardware MIDI router independently (audio never fails just because MIDI failed).
        let (midi_router, hw_midi_tx) = match NativeMidiRouter::start() {
            Ok((router, _status)) => {
                let tx = router.packet_sender();
                (Some(router), Some(tx))
            }
            Err(_) => (None, None),
        };

        // Background non-blocking fanout thread: forwards outgoing MIDI batches to hardware `midir`,
        // optional Windows user-mode WinMM virtual bridge, and WebView UI observers (`onMidiOut`).
        let (fanout_tx, fanout_rx) = bounded::<Vec<RawMidiPacket>>(64);
        let fanout_tx_for_host = fanout_tx.clone();
        let midi_out_ui_tx: Arc<Mutex<Option<Sender<Vec<NativeMidiOutputPacket>>>>> =
            Arc::new(Mutex::new(None));
        let winmm_bridge: Arc<Mutex<Option<WinmmVirtualBridge>>> = Arc::new(Mutex::new(None));
        let is_winmm_virtual_out_active = Arc::new(AtomicBool::new(false));
        let ui_tx_for_fanout = Arc::clone(&midi_out_ui_tx);
        let winmm_for_fanout = Arc::clone(&winmm_bridge);
        let winmm_out_flag_for_fanout = Arc::clone(&is_winmm_virtual_out_active);
        let midi_fanout_thread = thread::Builder::new()
            .name("midistage-midi-out-fanout".to_owned())
            .spawn(move || {
                midi_out_fanout_loop(
                    fanout_rx,
                    hw_midi_tx,
                    winmm_for_fanout,
                    winmm_out_flag_for_fanout,
                    ui_tx_for_fanout,
                );
            })
            .map_err(|err| NativeError::Midi(err.to_string()))?;

        let device_switch_gen = Arc::new(AtomicU64::new(0));
        let gen_for_thread = Arc::clone(&device_switch_gen);

        let host_thread = thread::Builder::new()
            .name("midistage-cpal-host".to_owned())
            .spawn(move || {
                audio_host_loop(
                    preferred_device,
                    audio_cmd_rx,
                    host_ctrl_rx,
                    init_tx,
                    snapshot_for_thread,
                    Some(fanout_tx_for_host),
                    gen_for_thread,
                );
            })
            .map_err(|err| NativeError::Audio(err.to_string()))?;

        let status = init_rx.recv().map_err(|_| NativeError::ChannelClosed)??;

        Ok(Self {
            audio_cmd_tx,
            host_ctrl_tx,
            host_thread: Some(host_thread),
            midi_fanout_thread: Some(midi_fanout_thread),
            midi_fanout_tx: Some(fanout_tx),
            snapshot,
            audio_status: Arc::new(Mutex::new(status)),
            device_switch_gen,
            midi_router: Mutex::new(midi_router),
            midi_in_router: NativeMidiInputRouter::new(),
            midi_out_ui_tx,
            winmm_bridge,
            is_winmm_virtual_out_active,
            is_midi_out_port_selected: AtomicBool::new(false),
            is_observing_midi_out: AtomicBool::new(false),
        })
    }

    fn sync_emit_external_midi(&self) {
        let should_emit = self.is_midi_out_port_selected.load(Ordering::Relaxed)
            || self.is_winmm_virtual_out_active.load(Ordering::Relaxed)
            || self.is_observing_midi_out.load(Ordering::Relaxed);
        let _ = self
            .audio_cmd_tx
            .send(AudioCommand::SetEmitExternalMidi(should_emit));
    }

    #[cfg(windows)]
    fn ensure_winmm_bridge_started(&self) -> Result<(), NativeError> {
        let mut guard = self
            .winmm_bridge
            .lock()
            .map_err(|_| NativeError::Midi("WinMM virtual bridge lock poisoned".to_owned()))?;
        if guard.is_none() {
            let bridge = WinmmVirtualBridge::start(None).map_err(NativeError::Midi)?;
            *guard = Some(bridge);
        }
        Ok(())
    }

    /// Queries the status of the pure-Rust Windows user-mode WinMM virtual MIDI DLL (`Drivers32`).
    pub fn winmm_driver_status(&self) -> WinmmDriverStatus {
        midistage_winmm::query_driver_status()
    }

    /// Extracts the embedded pure-Rust `midistage_winmm.dll` from the host binary and registers it
    /// in Windows `HKLM\...\Drivers32` (automatically prompting UAC once if not already elevated).
    pub fn install_winmm_driver(
        &self,
        port_name: Option<&str>,
    ) -> Result<WinmmDriverStatus, NativeError> {
        midistage_winmm::install_embedded_driver(port_name).map_err(NativeError::Midi)
    }

    /// Unregisters `midistage_winmm.dll` from Windows `HKLM\...\Drivers32` and cleans up the
    /// extracted DLL (prompting UAC once if currently registered and not already elevated).
    pub fn uninstall_winmm_driver(&self) -> Result<WinmmDriverStatus, NativeError> {
        midistage_winmm::uninstall_embedded_driver().map_err(NativeError::Midi)
    }

    pub fn audio_status(&self) -> NativeAudioStatus {
        self.audio_status
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or(NativeAudioStatus {
                is_ready: false,
                sample_rate: 48_000,
                device_name: None,
                attempts: Vec::new(),
            })
    }

    pub fn switch_output_device(
        &self,
        device_name: Option<String>,
    ) -> Result<NativeAudioStatus, NativeError> {
        let generation = self.device_switch_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let (reply_tx, reply_rx) = bounded(1);
        self.host_ctrl_tx
            .send(HostControl::SelectDevice {
                generation,
                device_name,
                reply: reply_tx,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        let status = reply_rx.recv().map_err(|_| NativeError::ChannelClosed)??;
        if let Ok(mut guard) = self.audio_status.lock() {
            *guard = status.clone();
        }
        Ok(status)
    }

    pub fn midi_status(&self) -> NativeMidiStatus {
        if let Ok(guard) = self.midi_router.lock() {
            if let Some(router) = guard.as_ref() {
                return router.status();
            }
        }
        NativeMidiStatus {
            is_ready: false,
            active_port_name: None,
            ports: Vec::new(),
            can_create_virtual_ports: crate::native_midi::CAN_CREATE_VIRTUAL_MIDI_PORTS,
            attempts: vec![CapabilityAttempt {
                backend: "tauri-native-midir".to_owned(),
                is_ok: false,
                reason: Some("native MIDI router unavailable".to_owned()),
            }],
        }
    }

    pub fn list_midi_ports(&self) -> Result<Vec<NativeMidiPortInfo>, NativeError> {
        let guard = self
            .midi_router
            .lock()
            .map_err(|_| NativeError::Midi("MIDI router lock poisoned".to_owned()))?;
        match guard.as_ref() {
            Some(router) => router.list_ports(),
            None => Ok(Vec::new()),
        }
    }

    pub fn select_midi_port(&self, port_index: Option<usize>) -> Result<Option<String>, NativeError> {
        self.select_midi_port_named(port_index, None, None)
    }

    pub fn select_midi_port_named(
        &self,
        port_index: Option<usize>,
        display_name: Option<String>,
        client_name: Option<String>,
    ) -> Result<Option<String>, NativeError> {
        if port_index.is_none() {
            self.is_winmm_virtual_out_active
                .store(false, Ordering::Relaxed);
        }
        let selected = {
            let guard = self
                .midi_router
                .lock()
                .map_err(|_| NativeError::Midi("MIDI router lock poisoned".to_owned()))?;
            match guard.as_ref() {
                Some(router) => router.select_port_named(port_index, display_name, client_name)?,
                None => return Err(NativeError::Midi("native MIDI router unavailable".to_owned())),
            }
        };
        self.is_midi_out_port_selected
            .store(selected.is_some(), Ordering::Relaxed);
        self.sync_emit_external_midi();
        Ok(selected)
    }

    /// Creates a virtual MIDI output port with a user-chosen display name (e.g. `"museason"`).
    /// - macOS / Linux / iOS: native CoreMIDI / ALSA / JACK via `midir::os::unix::VirtualOutput`.
    /// - Windows: pure-Rust user-mode WinMM Named Pipe bridge (`midistage_winmm.dll`, zero `loopMIDI`).
    pub fn create_virtual_midi_output(
        &self,
        port_name: Option<&str>,
        client_name: Option<&str>,
    ) -> Result<VirtualMidiCreated, NativeError> {
        #[cfg(windows)]
        {
            let clean_name = midistage_winmm::sanitize_winmm_port_name(port_name)
                .map_err(NativeError::Midi)?;
            let _ = midistage_winmm::set_configured_port_name(&clean_name);
            let resolved_client = client_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| clean_name.clone());
            self.ensure_winmm_bridge_started()?;
            self.is_winmm_virtual_out_active
                .store(true, Ordering::Relaxed);
            self.sync_emit_external_midi();
            let status = midistage_winmm::query_driver_status();
            Ok(VirtualMidiCreated {
                name: clean_name,
                client_name: resolved_client,
                transport: "winmm-user-drv",
                is_driver_registered: status.is_registered,
            })
        }

        #[cfg(not(windows))]
        {
            let created_name = {
                let guard = self
                    .midi_router
                    .lock()
                    .map_err(|_| NativeError::Midi("MIDI router lock poisoned".to_owned()))?;
                match guard.as_ref() {
                    Some(router) => router.create_virtual_port(port_name, client_name)?,
                    None => {
                        return Err(NativeError::Midi("native MIDI router unavailable".to_owned()))
                    }
                }
            };
            let resolved_client = client_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| created_name.clone());
            self.is_midi_out_port_selected
                .store(true, Ordering::Relaxed);
            self.sync_emit_external_midi();
            Ok(VirtualMidiCreated {
                name: created_name,
                client_name: resolved_client,
                transport: "coremidi-alsa",
                is_driver_registered: true,
            })
        }
    }

    /// Sends a real-time 2- or 3-byte MIDI message immediately to the active external/virtual MIDI
    /// output port (hardware `midir` + Windows WinMM virtual bridge) and mirrors it to `onMidiOut`.
    pub fn send_midi_out(&self, status: u8, data1: u8, data2: u8) -> Result<(), NativeError> {
        let pkt = RawMidiPacket {
            sample_offset: 0,
            status,
            data1: data1 & 0x7F,
            data2: data2 & 0x7F,
        };
        if let Some(ref tx) = self.midi_fanout_tx {
            let _ = tx.try_send(vec![pkt]);
        }
        Ok(())
    }

    /// Mutes or unmutes local `cpal` synth output without pausing playback or external MIDI OUT
    /// (prevents double-layered audio when sending MIDI to Cubase or an external hardware synth).
    pub fn set_local_audio_muted(&self, is_muted: bool) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SetLocalAudioMuted(is_muted))
            .map_err(|_| NativeError::ChannelClosed)
    }

    /// Attaches or detaches a non-blocking observer channel for outgoing engine MIDI batches
    /// (used by JS `onMidiOut` and Tauri->WebMIDI fallback without ever blocking real-time audio).
    pub fn set_midi_output_observer(
        &self,
        observer_tx: Option<Sender<Vec<NativeMidiOutputPacket>>>,
    ) -> Result<(), NativeError> {
        let is_enabled = observer_tx.is_some();
        {
            let mut guard = self
                .midi_out_ui_tx
                .lock()
                .map_err(|_| NativeError::Midi("MIDI output observer lock poisoned".to_owned()))?;
            *guard = observer_tx;
        }
        self.is_observing_midi_out
            .store(is_enabled, Ordering::Relaxed);
        self.sync_emit_external_midi();
        Ok(())
    }

    pub fn list_midi_input_ports(&self) -> Result<Vec<NativeMidiPortInfo>, NativeError> {
        self.midi_in_router.list_input_ports()
    }

    pub fn select_midi_input_port(
        &self,
        port_index: Option<usize>,
        should_route_to_audio: bool,
        ui_event_tx: Option<Sender<NativeMidiInputMessage>>,
    ) -> Result<Option<String>, NativeError> {
        self.select_midi_input_port_named(
            port_index,
            None,
            None,
            should_route_to_audio,
            ui_event_tx,
        )
    }

    pub fn select_midi_input_port_named(
        &self,
        port_index: Option<usize>,
        display_name: Option<&str>,
        client_name: Option<&str>,
        should_route_to_audio: bool,
        ui_event_tx: Option<Sender<NativeMidiInputMessage>>,
    ) -> Result<Option<String>, NativeError> {
        self.select_midi_input_port_full(
            port_index,
            display_name,
            client_name,
            should_route_to_audio,
            false,
            ui_event_tx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn select_midi_input_port_full(
        &self,
        port_index: Option<usize>,
        display_name: Option<&str>,
        client_name: Option<&str>,
        should_route_to_audio: bool,
        should_forward_to_midi_out: bool,
        ui_event_tx: Option<Sender<NativeMidiInputMessage>>,
    ) -> Result<Option<String>, NativeError> {
        // Detach any active Windows WinMM virtual inbound callback first.
        if let Ok(guard) = self.winmm_bridge.lock() {
            if let Some(ref bridge) = *guard {
                bridge.set_inbound_callback(None);
            }
        }
        let tx = self.audio_cmd_tx.clone();
        let thru_tx = if should_forward_to_midi_out {
            self.midi_fanout_tx.clone()
        } else {
            None
        };
        let route_any = should_route_to_audio || should_forward_to_midi_out;
        self.midi_in_router.select_input_port_named(
            port_index,
            display_name,
            client_name,
            route_any,
            move |status, data1, data2| {
                // Direct hardware MIDI -> cpal audio thread with zero JS round-trip!
                if should_route_to_audio {
                    let _ = tx.try_send(AudioCommand::LiveMidi {
                        status,
                        data1,
                        data2,
                    });
                }
                if let Some(ref out_tx) = thru_tx {
                    let _ = out_tx.try_send(vec![RawMidiPacket {
                        sample_offset: 0,
                        status,
                        data1,
                        data2,
                    }]);
                }
            },
            ui_event_tx,
        )
    }

    pub fn create_virtual_midi_input(
        &self,
        port_name: Option<&str>,
        client_name: Option<&str>,
        should_route_to_audio: bool,
        ui_event_tx: Option<Sender<NativeMidiInputMessage>>,
    ) -> Result<VirtualMidiCreated, NativeError> {
        self.create_virtual_midi_input_full(
            port_name,
            client_name,
            should_route_to_audio,
            false,
            ui_event_tx,
        )
    }

    /// Creates a virtual MIDI input port with a user-chosen display name (e.g. `"museason"`).
    /// - macOS / Linux / iOS: native CoreMIDI / ALSA / JACK via `midir::os::unix::VirtualInput`.
    /// - Windows: pure-Rust user-mode WinMM Named Pipe bridge (`midistage_winmm.dll`, zero `loopMIDI`).
    pub fn create_virtual_midi_input_full(
        &self,
        port_name: Option<&str>,
        client_name: Option<&str>,
        should_route_to_audio: bool,
        should_forward_to_midi_out: bool,
        ui_event_tx: Option<Sender<NativeMidiInputMessage>>,
    ) -> Result<VirtualMidiCreated, NativeError> {
        #[cfg(windows)]
        {
            let clean_name = midistage_winmm::sanitize_winmm_port_name(port_name)
                .map_err(NativeError::Midi)?;
            let _ = midistage_winmm::set_configured_port_name(&clean_name);
            let resolved_client = client_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| clean_name.clone());

            // Disconnect any previous physical midir input connection cleanly.
            let _ = self
                .midi_in_router
                .select_input_port(None, false, |_, _, _| {}, None);

            self.ensure_winmm_bridge_started()?;

            let audio_tx = self.audio_cmd_tx.clone();
            let thru_tx = if should_forward_to_midi_out {
                self.midi_fanout_tx.clone()
            } else {
                None
            };
            let origin = std::time::Instant::now();
            let cb: midistage_winmm::InboundMidiCallback = Arc::new(move |status, data1, data2| {
                if should_route_to_audio {
                    let _ = audio_tx.try_send(AudioCommand::LiveMidi {
                        status,
                        data1,
                        data2,
                    });
                }
                if let Some(ref out_tx) = thru_tx {
                    let _ = out_tx.try_send(vec![RawMidiPacket {
                        sample_offset: 0,
                        status,
                        data1,
                        data2,
                    }]);
                }
                if let Some(ref ui_tx) = ui_event_tx {
                    let _ = ui_tx.try_send(NativeMidiInputMessage {
                        status,
                        data1,
                        data2,
                        timestamp_micros: origin.elapsed().as_micros() as u64,
                    });
                }
            });

            if let Ok(guard) = self.winmm_bridge.lock() {
                if let Some(ref bridge) = *guard {
                    bridge.set_inbound_callback(Some(cb));
                }
            }

            let status = midistage_winmm::query_driver_status();
            Ok(VirtualMidiCreated {
                name: clean_name,
                client_name: resolved_client,
                transport: "winmm-user-drv",
                is_driver_registered: status.is_registered,
            })
        }

        #[cfg(not(windows))]
        {
            let tx = self.audio_cmd_tx.clone();
            let thru_tx = if should_forward_to_midi_out {
                self.midi_fanout_tx.clone()
            } else {
                None
            };
            let route_any = should_route_to_audio || should_forward_to_midi_out;
            let (resolved_port, resolved_client) = self.midi_in_router.create_virtual_input(
                port_name,
                client_name,
                route_any,
                move |status, data1, data2| {
                    if should_route_to_audio {
                        let _ = tx.try_send(AudioCommand::LiveMidi {
                            status,
                            data1,
                            data2,
                        });
                    }
                    if let Some(ref out_tx) = thru_tx {
                        let _ = out_tx.try_send(vec![RawMidiPacket {
                            sample_offset: 0,
                            status,
                            data1,
                            data2,
                        }]);
                    }
                },
                ui_event_tx,
            )?;
            Ok(VirtualMidiCreated {
                name: resolved_port,
                client_name: resolved_client,
                transport: "coremidi-alsa",
                is_driver_registered: true,
            })
        }
    }

    pub fn send_live_midi(&self, status: u8, data1: u8, data2: u8) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .try_send(AudioCommand::LiveMidi {
                status,
                data1,
                data2,
            })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn set_live_soundfont(
        &self,
        channel: Option<u8>,
        sound_font_id: Option<String>,
    ) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SetLiveSoundFont {
                channel,
                sound_font_id,
            })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn load_midi(&self, bytes: Vec<u8>) -> Result<LoadSummary, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::LoadMidi { bytes, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn load_score(&self, score: PlaybackScore) -> Result<LoadSummary, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::LoadScore { score, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn load_soundfont_bytes(&self, bytes: Vec<u8>) -> Result<usize, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::LoadSoundFontFull { bytes, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn load_soundfont_file(&self, file_path: &Path) -> Result<usize, NativeError> {
        let bytes = fs::read(file_path)?;
        self.load_soundfont_bytes(bytes)
    }

    pub fn clear_soundfont(&self) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::ClearSoundFontFull)
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn load_soundfont_slot(
        &self,
        bank: u16,
        program: u8,
        bytes: Vec<u8>,
    ) -> Result<(), NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::LoadSoundFontSlot {
                bank,
                program,
                bytes,
                reply,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn unload_soundfont_slot(&self, bank: u16, program: u8) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::UnloadSoundFontSlot { bank, program })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn load_sample_wav_slot(
        &self,
        bank: u16,
        program: u8,
        bytes: Vec<u8>,
        config: SampleZoneConfig,
        should_replace_slot: bool,
    ) -> Result<(), NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::LoadSampleWavSlot {
                bank,
                program,
                bytes,
                config,
                should_replace_slot,
                reply,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn load_sample_wav_file(
        &self,
        bank: u16,
        program: u8,
        file_path: &Path,
        config: SampleZoneConfig,
        should_replace_slot: bool,
    ) -> Result<(), NativeError> {
        let bytes = fs::read(file_path)?;
        self.load_sample_wav_slot(bank, program, bytes, config, should_replace_slot)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load_sample_pcm_slot(
        &self,
        bank: u16,
        program: u8,
        pcm_i16: Vec<i16>,
        channels: u16,
        sample_rate: u32,
        config: SampleZoneConfig,
        should_replace_slot: bool,
    ) -> Result<(), NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::LoadSamplePcmSlot {
                bank,
                program,
                pcm_i16,
                channels,
                sample_rate,
                config,
                should_replace_slot,
                reply,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn unload_sample_slot(&self, bank: u16, program: u8) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::UnloadSampleSlot { bank, program })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn set_slot_budget(
        &self,
        max_slot_count: usize,
        max_slot_bytes: usize,
    ) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SetSlotBudget {
                max_slot_count,
                max_slot_bytes,
            })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn slot_memory_stats(&self) -> Result<SlotMemoryStats, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::GetSlotStats { reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)
    }

    pub fn register_soundfont_bytes(
        &self,
        id: String,
        bytes: Vec<u8>,
    ) -> Result<RegisteredSoundFontInfo, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::RegisterSoundFont { id, bytes, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn register_soundfont_file(
        &self,
        id: String,
        file_path: &Path,
    ) -> Result<RegisteredSoundFontInfo, NativeError> {
        let bytes = fs::read(file_path)?;
        self.register_soundfont_bytes(id, bytes)
    }

    pub fn register_sample_wav(
        &self,
        id: String,
        bytes: Vec<u8>,
        config: SampleZoneConfig,
        should_replace: bool,
    ) -> Result<RegisteredSoundFontInfo, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::RegisterSampleWav {
                id,
                bytes,
                config,
                should_replace,
                reply,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn register_sample_pcm(
        &self,
        id: String,
        pcm_i16: Vec<i16>,
        channels: u16,
        sample_rate: u32,
        config: SampleZoneConfig,
        should_replace: bool,
    ) -> Result<RegisteredSoundFontInfo, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::RegisterSamplePcm {
                id,
                pcm_i16,
                channels,
                sample_rate,
                config,
                should_replace,
                reply,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn register_synth_json(
        &self,
        id: String,
        json_bytes: Vec<u8>,
    ) -> Result<RegisteredSoundFontInfo, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::RegisterSynthJson {
                id,
                json_bytes,
                reply,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn register_synth_file(
        &self,
        id: String,
        file_path: &Path,
    ) -> Result<RegisteredSoundFontInfo, NativeError> {
        let json_bytes = fs::read(file_path)?;
        self.register_synth_json(id, json_bytes)
    }

    pub fn has_soundfont(&self, id: String) -> Result<bool, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::HasSoundFont { id, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)
    }

    pub fn unregister_soundfont(&self, id: String) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::UnregisterSoundFont { id })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn list_soundfonts(&self) -> Result<Vec<RegisteredSoundFontInfo>, NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::ListSoundFonts { reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)
    }

    pub fn play(&self) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::Play)
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn pause(&self) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::Pause)
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn stop(&self) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::Stop)
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn seek_tick(&self, tick: u64) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SeekTick(tick))
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn seek_seconds(&self, seconds: f64) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SeekSeconds(seconds))
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn seek_bar_beat(&self, bar: u32, beat: u32) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SeekBarBeat { bar, beat })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn set_speed_ratio(&self, ratio: f64) -> Result<(), NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::SetSpeedRatio { ratio, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn set_transpose(&self, semitones: i8) -> Result<(), NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::SetTranspose { semitones, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn set_loop_range(&self, range: Option<(u64, u64)>) -> Result<(), NativeError> {
        let (reply, rx) = bounded(1);
        self.audio_cmd_tx
            .send(AudioCommand::SetLoopRange { range, reply })
            .map_err(|_| NativeError::ChannelClosed)?;
        rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn set_track_mute(&self, track_index: usize, is_muted: bool) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SetTrackMute {
                track_index,
                is_muted,
            })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn set_track_solo(&self, track_index: usize, is_solo: bool) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SetTrackSolo {
                track_index,
                is_solo,
            })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn set_metronome(&self, is_enabled: bool, volume: f32) -> Result<(), NativeError> {
        self.audio_cmd_tx
            .send(AudioCommand::SetMetronome { is_enabled, volume })
            .map_err(|_| NativeError::ChannelClosed)
    }

    pub fn playhead_snapshot(&self) -> PlayheadSnapshot {
        self.snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }
}

impl Drop for NativeMidiStage {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.midi_out_ui_tx.lock() {
            *guard = None;
        }
        self.is_winmm_virtual_out_active
            .store(false, Ordering::Relaxed);
        if let Ok(mut guard) = self.winmm_bridge.lock() {
            *guard = None;
        }
        let _ = self.host_ctrl_tx.send(HostControl::Shutdown);
        if let Some(handle) = self.host_thread.take() {
            let _ = handle.join();
        }
        self.midi_fanout_tx = None;
        if let Some(handle) = self.midi_fanout_thread.take() {
            let _ = handle.join();
        }
    }
}

fn midi_out_fanout_loop(
    fanout_rx: Receiver<Vec<RawMidiPacket>>,
    hw_midi_tx: Option<Sender<Vec<RawMidiPacket>>>,
    winmm_bridge: Arc<Mutex<Option<WinmmVirtualBridge>>>,
    is_winmm_virtual_out_active: Arc<AtomicBool>,
    ui_observer_tx: Arc<Mutex<Option<Sender<Vec<NativeMidiOutputPacket>>>>>,
) {
    while let Ok(packets) = fanout_rx.recv() {
        if packets.is_empty() {
            continue;
        }
        // 1. Broadcast to connected Windows user-mode WinMM external DAWs (Cubase, etc.) if active.
        if is_winmm_virtual_out_active.load(Ordering::Relaxed) {
            if let Ok(guard) = winmm_bridge.lock() {
                if let Some(ref bridge) = *guard {
                    let wire: Vec<(u8, u8, u8)> = packets
                        .iter()
                        .map(|p| (p.status, p.data1, p.data2))
                        .collect();
                    bridge.send_batch(&wire);
                }
            }
        }
        // 2. Mirror to WebView UI observers (`onMidiOut`) without blocking audio.
        let maybe_ui_tx = ui_observer_tx.lock().ok().and_then(|guard| guard.clone());
        if let Some(ui_tx) = maybe_ui_tx {
            let ui_packets: Vec<NativeMidiOutputPacket> = packets
                .iter()
                .map(|pkt| NativeMidiOutputPacket {
                    sample_offset: pkt.sample_offset,
                    status: pkt.status,
                    data1: pkt.data1,
                    data2: pkt.data2,
                })
                .collect();
            let _ = ui_tx.try_send(ui_packets);
        }
        // 3. Forward to physical / Unix virtual `midir::MidiOutput`.
        if let Some(ref hw_tx) = hw_midi_tx {
            let _ = hw_tx.try_send(packets);
        }
    }
}

fn audio_host_loop(
    preferred_device: Option<String>,
    audio_cmd_rx: Receiver<AudioCommand>,
    host_ctrl_rx: Receiver<HostControl>,
    init_tx: Sender<Result<NativeAudioStatus, NativeError>>,
    snapshot: Arc<Mutex<PlayheadSnapshot>>,
    midi_tx: Option<Sender<Vec<RawMidiPacket>>>,
    device_switch_gen: Arc<AtomicU64>,
) {
    let mut active_stream: Option<Stream> = match open_output_stream(
        preferred_device.as_deref(),
        audio_cmd_rx.clone(),
        Arc::clone(&snapshot),
        midi_tx.clone(),
    ) {
        Ok((stream, status)) => {
            let _ = init_tx.send(Ok(status));
            Some(stream)
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    while let Ok(ctrl) = host_ctrl_rx.recv() {
        match ctrl {
            HostControl::SelectDevice {
                generation,
                device_name,
                reply,
            } => {
                // If a newer device switch arrived while queued, skip stale request cleanly.
                if generation < device_switch_gen.load(Ordering::SeqCst) {
                    let _ = reply.send(Err(NativeError::Audio(
                        "superseded by newer device selection".to_owned(),
                    )));
                    continue;
                }
                // Drop old stream before opening the new device.
                drop(active_stream.take());
                match open_output_stream(
                    device_name.as_deref(),
                    audio_cmd_rx.clone(),
                    Arc::clone(&snapshot),
                    midi_tx.clone(),
                ) {
                    Ok((stream, status)) => {
                        active_stream = Some(stream);
                        let _ = reply.send(Ok(status));
                    }
                    Err(err) => {
                        // Fall back to default shared output device automatically.
                        match open_output_stream(
                            None,
                            audio_cmd_rx.clone(),
                            Arc::clone(&snapshot),
                            midi_tx.clone(),
                        ) {
                            Ok((stream, mut status)) => {
                                status.attempts.insert(
                                    0,
                                    CapabilityAttempt {
                                        backend: "tauri-native-cpal-requested".to_owned(),
                                        is_ok: false,
                                        reason: Some(err.to_string()),
                                    },
                                );
                                active_stream = Some(stream);
                                let _ = reply.send(Ok(status));
                            }
                            Err(fallback_err) => {
                                let _ = reply.send(Err(fallback_err));
                            }
                        }
                    }
                }
            }
            HostControl::Shutdown => {
                drop(active_stream.take());
                break;
            }
        }
    }
}

fn open_output_stream(
    preferred_name: Option<&str>,
    cmd_rx: Receiver<AudioCommand>,
    snapshot: Arc<Mutex<PlayheadSnapshot>>,
    midi_tx: Option<Sender<Vec<RawMidiPacket>>>,
) -> Result<(Stream, NativeAudioStatus), NativeError> {
    let host = cpal::default_host();
    let mut attempts = Vec::new();

    let selected_device = if let Some(target_name) = preferred_name {
        let matched = host.output_devices().ok().and_then(|mut iter| {
            iter.find(|d| d.name().ok().as_deref() == Some(target_name))
        });
        match matched {
            Some(dev) => Some(dev),
            None => {
                attempts.push(CapabilityAttempt {
                    backend: "tauri-native-cpal-preferred".to_owned(),
                    is_ok: false,
                    reason: Some(format!("preferred output device not found: {target_name}")),
                });
                host.default_output_device()
            }
        }
    } else {
        host.default_output_device()
    };

    let device = selected_device
        .ok_or_else(|| NativeError::Audio("no system audio output device available".to_owned()))?;
    let device_name = device.name().ok();
    let supported = device
        .default_output_config()
        .map_err(|err| NativeError::Audio(err.to_string()))?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let sample_rate = config.sample_rate.0;
    let channels = usize::from(config.channels.max(1));

    let engine = MidiStageEngine::new(sample_rate)?;
    let stream = build_typed_stream(
        &device,
        &config,
        sample_format,
        channels,
        engine,
        cmd_rx,
        snapshot,
        midi_tx,
    )?;

    stream
        .play()
        .map_err(|err| NativeError::Audio(err.to_string()))?;

    attempts.push(CapabilityAttempt {
        backend: "tauri-native-cpal".to_owned(),
        is_ok: true,
        reason: None,
    });

    Ok((
        stream,
        NativeAudioStatus {
            is_ready: true,
            sample_rate,
            device_name,
            attempts,
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_typed_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    channels: usize,
    mut engine: MidiStageEngine,
    cmd_rx: Receiver<AudioCommand>,
    snapshot: Arc<Mutex<PlayheadSnapshot>>,
    midi_tx: Option<Sender<Vec<RawMidiPacket>>>,
) -> Result<Stream, NativeError> {
    let mut left = vec![0.0_f32; 1024];
    let mut right = vec![0.0_f32; 1024];
    let err_fn = |err| {
        eprintln!("[midistage] cpal audio stream error: {err}");
    };

    let stream = match sample_format {
        SampleFormat::F32 => device
            .build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    let frames = data.len() / channels;
                    if frames == 0 {
                        return;
                    }
                    ensure_buffers(&mut left, &mut right, frames);
                    process_audio_block(
                        &mut engine,
                        &cmd_rx,
                        &snapshot,
                        midi_tx.as_ref(),
                        &mut left[..frames],
                        &mut right[..frames],
                    );
                    write_interleaved_f32(data, channels, &left[..frames], &right[..frames]);
                },
                err_fn,
                None,
            )
            .map_err(|err| NativeError::Audio(err.to_string()))?,
        SampleFormat::I16 => device
            .build_output_stream(
                config,
                move |data: &mut [i16], _| {
                    let frames = data.len() / channels;
                    if frames == 0 {
                        return;
                    }
                    ensure_buffers(&mut left, &mut right, frames);
                    process_audio_block(
                        &mut engine,
                        &cmd_rx,
                        &snapshot,
                        midi_tx.as_ref(),
                        &mut left[..frames],
                        &mut right[..frames],
                    );
                    for f in 0..frames {
                        let l_i16 = (left[f].clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
                        let r_i16 = (right[f].clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
                        let base = f * channels;
                        data[base] = l_i16;
                        if channels > 1 {
                            data[base + 1] = r_i16;
                        }
                        for ch in 2..channels {
                            data[base + ch] = 0;
                        }
                    }
                },
                err_fn,
                None,
            )
            .map_err(|err| NativeError::Audio(err.to_string()))?,
        SampleFormat::U16 => device
            .build_output_stream(
                config,
                move |data: &mut [u16], _| {
                    let frames = data.len() / channels;
                    if frames == 0 {
                        return;
                    }
                    ensure_buffers(&mut left, &mut right, frames);
                    process_audio_block(
                        &mut engine,
                        &cmd_rx,
                        &snapshot,
                        midi_tx.as_ref(),
                        &mut left[..frames],
                        &mut right[..frames],
                    );
                    for f in 0..frames {
                        let l_u16 = ((left[f].clamp(-1.0, 1.0) * 0.5 + 0.5) * f32::from(u16::MAX))
                            as u16;
                        let r_u16 = ((right[f].clamp(-1.0, 1.0) * 0.5 + 0.5) * f32::from(u16::MAX))
                            as u16;
                        let base = f * channels;
                        data[base] = l_u16;
                        if channels > 1 {
                            data[base + 1] = r_u16;
                        }
                        for ch in 2..channels {
                            data[base + ch] = u16::MAX / 2;
                        }
                    }
                },
                err_fn,
                None,
            )
            .map_err(|err| NativeError::Audio(err.to_string()))?,
        other => {
            return Err(NativeError::Audio(format!(
                "unsupported cpal output sample format: {other:?}"
            )));
        }
    };

    Ok(stream)
}

#[inline]
fn ensure_buffers(left: &mut Vec<f32>, right: &mut Vec<f32>, frames: usize) {
    if left.len() < frames {
        left.resize(frames, 0.0);
    }
    if right.len() < frames {
        right.resize(frames, 0.0);
    }
}

fn process_audio_block(
    engine: &mut MidiStageEngine,
    cmd_rx: &Receiver<AudioCommand>,
    snapshot: &Arc<Mutex<PlayheadSnapshot>>,
    midi_tx: Option<&Sender<Vec<RawMidiPacket>>>,
    left: &mut [f32],
    right: &mut [f32],
) {
    // Non-blocking drain of pending commands.
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            AudioCommand::LoadMidi { bytes, reply } => {
                let _ = reply.send(engine.load_midi(&bytes).map_err(NativeError::from));
            }
            AudioCommand::LoadScore { score, reply } => {
                let _ = reply.send(engine.load_score(&score).map_err(NativeError::from));
            }
            AudioCommand::LoadSoundFontFull { bytes, reply } => {
                let _ = reply.send(
                    engine
                        .load_soundfont_full(&bytes)
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::ClearSoundFontFull => engine.clear_soundfont_full(),
            AudioCommand::LoadSoundFontSlot {
                bank,
                program,
                bytes,
                reply,
            } => {
                let _ = reply.send(
                    engine
                        .load_soundfont_slot(bank, program, &bytes)
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::UnloadSoundFontSlot { bank, program } => {
                engine.unload_soundfont_slot(bank, program);
            }
            AudioCommand::LoadSampleWavSlot {
                bank,
                program,
                bytes,
                config,
                should_replace_slot,
                reply,
            } => {
                let _ = reply.send(
                    engine
                        .load_sample_wav_slot(bank, program, &bytes, config, should_replace_slot)
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::LoadSamplePcmSlot {
                bank,
                program,
                pcm_i16,
                channels,
                sample_rate,
                config,
                should_replace_slot,
                reply,
            } => {
                let _ = reply.send(
                    engine
                        .load_sample_pcm_slot(
                            bank,
                            program,
                            &pcm_i16,
                            channels,
                            sample_rate,
                            config,
                            should_replace_slot,
                        )
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::UnloadSampleSlot { bank, program } => {
                engine.unload_sample_slot(bank, program);
            }
            AudioCommand::SetSlotBudget {
                max_slot_count,
                max_slot_bytes,
            } => {
                engine.set_slot_budget(max_slot_count, max_slot_bytes);
            }
            AudioCommand::GetSlotStats { reply } => {
                let _ = reply.send(engine.slot_memory_stats());
            }
            AudioCommand::RegisterSoundFont { id, bytes, reply } => {
                let _ = reply.send(
                    engine
                        .register_soundfont(&id, &bytes)
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::RegisterSampleWav {
                id,
                bytes,
                config,
                should_replace,
                reply,
            } => {
                let _ = reply.send(
                    engine
                        .register_sample_wav(&id, &bytes, config, should_replace)
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::RegisterSamplePcm {
                id,
                pcm_i16,
                channels,
                sample_rate,
                config,
                should_replace,
                reply,
            } => {
                let _ = reply.send(
                    engine
                        .register_sample_pcm(
                            &id,
                            &pcm_i16,
                            channels,
                            sample_rate,
                            config,
                            should_replace,
                        )
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::RegisterSynthJson {
                id,
                json_bytes,
                reply,
            } => {
                let _ = reply.send(
                    engine
                        .register_synth_json(&id, &json_bytes)
                        .map_err(NativeError::from),
                );
            }
            AudioCommand::HasSoundFont { id, reply } => {
                let _ = reply.send(engine.has_soundfont(&id));
            }
            AudioCommand::UnregisterSoundFont { id } => {
                engine.unregister_soundfont(&id);
            }
            AudioCommand::ListSoundFonts { reply } => {
                let _ = reply.send(engine.list_soundfonts());
            }
            AudioCommand::Play => engine.play(),
            AudioCommand::Pause => engine.pause(),
            AudioCommand::Stop => engine.stop(),
            AudioCommand::SeekTick(tick) => engine.seek_tick(tick),
            AudioCommand::SeekSeconds(sec) => engine.seek_seconds(sec),
            AudioCommand::SeekBarBeat { bar, beat } => engine.seek_bar_beat(bar, beat),
            AudioCommand::SetSpeedRatio { ratio, reply } => {
                let _ = reply.send(engine.set_speed_ratio(ratio).map_err(NativeError::from));
            }
            AudioCommand::SetTranspose { semitones, reply } => {
                let _ = reply.send(engine.set_transpose(semitones).map_err(NativeError::from));
            }
            AudioCommand::SetLoopRange { range, reply } => {
                let _ = reply.send(engine.set_loop_range(range).map_err(NativeError::from));
            }
            AudioCommand::SetTrackMute {
                track_index,
                is_muted,
            } => engine.set_track_mute(track_index, is_muted),
            AudioCommand::SetTrackSolo {
                track_index,
                is_solo,
            } => engine.set_track_solo(track_index, is_solo),
            AudioCommand::SetMetronome { is_enabled, volume } => {
                engine.set_metronome(is_enabled, volume);
            }
            AudioCommand::SetEmitExternalMidi(enabled) => {
                engine.set_emit_external_midi(enabled);
            }
            AudioCommand::SetLocalAudioMuted(is_muted) => {
                engine.set_local_audio_muted(is_muted);
            }
            AudioCommand::LiveMidi {
                status,
                data1,
                data2,
            } => {
                engine.send_live_midi(status, data1, data2);
            }
            AudioCommand::SetLiveSoundFont {
                channel,
                sound_font_id,
            } => {
                engine.set_live_soundfont(channel, sound_font_id.as_deref());
            }
        }
    }

    engine.render_stereo(left, right);

    if let Some(tx) = midi_tx {
        let packets = engine.drain_external_midi();
        if !packets.is_empty() {
            let _ = tx.try_send(packets);
        }
    }

    // Non-blocking snapshot publish: skip if UI thread is momentarily reading.
    if let Ok(mut guard) = snapshot.try_lock() {
        *guard = engine.playhead_snapshot();
    }
}

fn write_interleaved_f32(data: &mut [f32], channels: usize, left: &[f32], right: &[f32]) {
    let frames = left.len();
    for f in 0..frames {
        let base = f * channels;
        data[base] = left[f];
        if channels > 1 {
            data[base + 1] = right[f];
        }
        for ch in 2..channels {
            data[base + ch] = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_out_fanout_delivers_to_both_hardware_and_ui_observer() {
        let (fanout_tx, fanout_rx) = bounded::<Vec<RawMidiPacket>>(8);
        let (hw_tx, hw_rx) = bounded::<Vec<RawMidiPacket>>(8);
        let (ui_tx, ui_rx) = bounded::<Vec<NativeMidiOutputPacket>>(8);
        let ui_slot = Arc::new(Mutex::new(Some(ui_tx)));
        let ui_slot_clone = Arc::clone(&ui_slot);

        let winmm_slot: Arc<Mutex<Option<WinmmVirtualBridge>>> = Arc::new(Mutex::new(None));
        let winmm_flag = Arc::new(AtomicBool::new(false));
        let handle = thread::spawn(move || {
            midi_out_fanout_loop(fanout_rx, Some(hw_tx), winmm_slot, winmm_flag, ui_slot_clone);
        });

        let batch = vec![
            RawMidiPacket {
                sample_offset: 12,
                status: 0x90,
                data1: 60,
                data2: 104,
            },
            RawMidiPacket {
                sample_offset: 64,
                status: 0x80,
                data1: 60,
                data2: 0,
            },
        ];
        fanout_tx.send(batch.clone()).expect("send batch");

        let hw_received = hw_rx.recv().expect("hardware MIDI batch");
        assert_eq!(hw_received.len(), 2);
        assert_eq!(hw_received[0].data1, 60);

        let ui_received = ui_rx.recv().expect("UI MIDI output batch");
        assert_eq!(ui_received.len(), 2);
        assert_eq!(
            ui_received[0],
            NativeMidiOutputPacket {
                sample_offset: 12,
                status: 0x90,
                data1: 60,
                data2: 104,
            }
        );

        // Detach UI observer: hardware still works, UI receives nothing further.
        if let Ok(mut guard) = ui_slot.lock() {
            *guard = None;
        }
        fanout_tx.send(batch).expect("send second batch");
        assert_eq!(hw_rx.recv().expect("second hw batch").len(), 2);
        assert!(ui_rx.try_recv().is_err());

        drop(fanout_tx);
        handle.join().expect("fanout thread exits cleanly");
    }
}
