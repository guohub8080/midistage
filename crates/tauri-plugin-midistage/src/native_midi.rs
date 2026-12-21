use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{bounded, Receiver, Sender};
use midir::{MidiOutput, MidiOutputConnection};
use midistage_core::RawMidiPacket;

use crate::error::{CapabilityAttempt, NativeError, NativeMidiPortInfo, NativeMidiStatus};

enum MidiWorkerCommand {
    SendBatch(Vec<RawMidiPacket>),
    SelectPort {
        port_index: Option<usize>,
        reply: Sender<Result<Option<String>, NativeError>>,
    },
    Shutdown,
}

pub struct NativeMidiRouter {
    cmd_tx: Sender<MidiWorkerCommand>,
    worker: Option<JoinHandle<()>>,
    active_port_name: Arc<Mutex<Option<String>>>,
}

impl NativeMidiRouter {
    pub fn start() -> Result<(Self, NativeMidiStatus), NativeError> {
        let mut attempts = Vec::new();

        #[cfg(target_os = "android")]
        {
            if let Some(api_level) = android_sdk_api_level() {
                if api_level < 29 {
                    let reason = format!(
                        "android_api_below_29: AMidi requires Android API 29+, detected API {api_level}"
                    );
                    attempts.push(CapabilityAttempt {
                        backend: "tauri-native-midir".to_owned(),
                        is_ok: false,
                        reason: Some(reason.clone()),
                    });
                    return Err(NativeError::Midi(reason));
                }
            }
        }

        let probe_ports = match enumerate_ports() {
            Ok(ports) => {
                attempts.push(CapabilityAttempt {
                    backend: "tauri-native-midir".to_owned(),
                    is_ok: true,
                    reason: None,
                });
                ports
            }
            Err(err) => {
                attempts.push(CapabilityAttempt {
                    backend: "tauri-native-midir".to_owned(),
                    is_ok: false,
                    reason: Some(err.to_string()),
                });
                return Err(err);
            }
        };

        let (cmd_tx, cmd_rx) = bounded::<MidiWorkerCommand>(128);
        let active_port_name = Arc::new(Mutex::new(None));
        let active_clone = Arc::clone(&active_port_name);

        let worker = thread::Builder::new()
            .name("midistage-midi-out".to_owned())
            .spawn(move || midi_worker_loop(cmd_rx, active_clone))
            .map_err(|err| NativeError::Midi(err.to_string()))?;

        let status = NativeMidiStatus {
            is_ready: true,
            active_port_name: None,
            ports: probe_ports,
            attempts,
        };

        Ok((
            Self {
                cmd_tx,
                worker: Some(worker),
                active_port_name,
            },
            status,
        ))
    }

    pub fn packet_sender(&self) -> Sender<Vec<RawMidiPacket>> {
        // Expose a lightweight proxy via a dedicated forwarder if needed;
        // callers can also invoke `try_send_batch` directly.
        let (tx, rx) = bounded::<Vec<RawMidiPacket>>(64);
        let cmd_tx = self.cmd_tx.clone();
        let _ = thread::Builder::new()
            .name("midistage-midi-fwd".to_owned())
            .spawn(move || {
                while let Ok(batch) = rx.recv() {
                    if cmd_tx.try_send(MidiWorkerCommand::SendBatch(batch)).is_err() {
                        // Drop on congestion rather than blocking real-time audio.
                    }
                }
            });
        tx
    }

    pub fn try_send_batch(&self, packets: Vec<RawMidiPacket>) {
        if !packets.is_empty() {
            let _ = self.cmd_tx.try_send(MidiWorkerCommand::SendBatch(packets));
        }
    }

    pub fn list_ports(&self) -> Result<Vec<NativeMidiPortInfo>, NativeError> {
        enumerate_ports()
    }

    pub fn select_port(&self, port_index: Option<usize>) -> Result<Option<String>, NativeError> {
        let (reply_tx, reply_rx) = bounded(1);
        self.cmd_tx
            .send(MidiWorkerCommand::SelectPort {
                port_index,
                reply: reply_tx,
            })
            .map_err(|_| NativeError::ChannelClosed)?;
        reply_rx.recv().map_err(|_| NativeError::ChannelClosed)?
    }

    pub fn status(&self) -> NativeMidiStatus {
        let active = self
            .active_port_name
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        match enumerate_ports() {
            Ok(ports) => NativeMidiStatus {
                is_ready: true,
                active_port_name: active,
                ports,
                attempts: vec![CapabilityAttempt {
                    backend: "tauri-native-midir".to_owned(),
                    is_ok: true,
                    reason: None,
                }],
            },
            Err(err) => NativeMidiStatus {
                is_ready: false,
                active_port_name: active,
                ports: Vec::new(),
                attempts: vec![CapabilityAttempt {
                    backend: "tauri-native-midir".to_owned(),
                    is_ok: false,
                    reason: Some(err.to_string()),
                }],
            },
        }
    }
}

impl Drop for NativeMidiRouter {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(MidiWorkerCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn enumerate_ports() -> Result<Vec<NativeMidiPortInfo>, NativeError> {
    let midi_out = MidiOutput::new("midistage-probe")
        .map_err(|err| NativeError::Midi(err.to_string()))?;
    let ports = midi_out.ports();
    let mut list = Vec::with_capacity(ports.len());
    for (index, port) in ports.iter().enumerate() {
        let name = midi_out
            .port_name(port)
            .unwrap_or_else(|_| format!("MIDI Output {index}"));
        list.push(NativeMidiPortInfo {
            id: format!("native-midi-{index}"),
            index,
            name,
        });
    }
    Ok(list)
}

fn midi_worker_loop(
    cmd_rx: Receiver<MidiWorkerCommand>,
    active_port_name: Arc<Mutex<Option<String>>>,
) {
    let mut connection: Option<MidiOutputConnection> = None;

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            MidiWorkerCommand::SendBatch(packets) => {
                if let Some(conn) = connection.as_mut() {
                    for pkt in packets {
                        let status_hi = pkt.status & 0xF0;
                        let msg: &[u8] = if status_hi == 0xC0 || status_hi == 0xD0 {
                            &[pkt.status, pkt.data1]
                        } else {
                            &[pkt.status, pkt.data1, pkt.data2]
                        };
                        let _ = conn.send(msg);
                    }
                }
            }
            MidiWorkerCommand::SelectPort { port_index, reply } => {
                // Close previous connection first.
                connection = None;
                let result = match port_index {
                    None => {
                        if let Ok(mut guard) = active_port_name.lock() {
                            *guard = None;
                        }
                        Ok(None)
                    }
                    Some(idx) => connect_port_by_index(idx).map(|(conn, name)| {
                        connection = Some(conn);
                        if let Ok(mut guard) = active_port_name.lock() {
                            *guard = Some(name.clone());
                        }
                        Some(name)
                    }),
                };
                let _ = reply.send(result);
            }
            MidiWorkerCommand::Shutdown => break,
        }
    }
}

fn connect_port_by_index(index: usize) -> Result<(MidiOutputConnection, String), NativeError> {
    let midi_out =
        MidiOutput::new("midistage").map_err(|err| NativeError::Midi(err.to_string()))?;
    let ports = midi_out.ports();
    let port = ports
        .get(index)
        .ok_or_else(|| NativeError::Midi(format!("MIDI port index {index} out of range")))?;
    let name = midi_out
        .port_name(port)
        .unwrap_or_else(|_| format!("MIDI Output {index}"));
    let conn = midi_out
        .connect(port, "midistage-out")
        .map_err(|err| NativeError::Midi(err.to_string()))?;
    Ok((conn, name))
}

#[cfg(target_os = "android")]
fn android_sdk_api_level() -> Option<u32> {
    // Allow host glue or Android runtime environment to expose SDK level when queried.
    std::env::var("ANDROID_API_LEVEL")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
}
