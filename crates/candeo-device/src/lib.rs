//! Hardware access and device descriptions.
//!
//! The transport layer is isolated here so that [`candeo_protocol`] stays pure,
//! testable without hardware, and free of system dependencies.

use candeo_protocol::{CommandId, Rgb};

pub mod definition;
pub mod groups;
pub mod inspection;
pub mod layout;
pub mod lighting;

pub use inspection::{Check, Inspection, Verdict, Warning};
pub use layout::{
    FirmwareEffect, Key, Layout, Lights, Outline, Port, Region, Shape, Text, NO_SCANCODE,
};
pub use lighting::{Lighting, Outgoing, Wire};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("device not found (VID {vid:#06x}, PID {pid:#06x})")]
    NotFound { vid: u16, pid: u16 },
    #[error("HID access: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error("row {row} is outside the matrix ({rows} rows)")]
    RowOutOfRange { row: u8, rows: u8 },
    #[error(
        "command {command} not sent: on open, this firmware answered that it does not know it"
    )]
    Refused { command: CommandId },
    /// Said rather than approximated: a device that draws nothing by itself must
    /// not look like one running an effect.
    #[error("{device} has no firmware effect of its own")]
    NoFirmwareEffect { device: &'static str },
    #[error("{device} is addressed key by key, not by rows")]
    NoRowWrite { device: &'static str },
    #[error("{device} does not dim: its firmware has no brightness")]
    NoBrightness { device: &'static str },
}

/// An open keyboard, ready to receive commands.
pub struct Keyboard {
    device: hidapi::HidDevice,
    layout: &'static Layout,
    inspection: Inspection,
}

impl Keyboard {
    /// Opens the first device matching the given layout, then inspects it.
    ///
    /// On Windows, lighting goes through one specific interface of the composite
    /// device (`interface_number`): opening the wrong one yields a valid handle on
    /// which every write fails silently. See [`Layout::is_lighting_interface`].
    ///
    /// # Inspection happens here, and nowhere else
    ///
    /// Three paths open a device — adoption at startup, adoption on demand, the
    /// one-off open — and a fourth is coming. Leaving each of them to inspect is
    /// waiting for the one that forgets, and ending up, on that path, with a
    /// keyboard nobody knows what it understands. Here, a `Keyboard` without an
    /// inspection cannot exist.
    ///
    /// It never makes the open fail: a device that does not answer reads is still
    /// a device that receives our writes, and refusing it for that would block the
    /// lighting on a question left unanswered. See [`inspection`].
    pub fn open(api: &hidapi::HidApi, layout: &'static Layout) -> Result<Self, Error> {
        Ok(Self::open_if(api, layout, |_| true)?.expect("a unit nobody refuses is opened"))
    }

    /// [`Self::open`], unless `accept` refuses the unit the device names: its
    /// serial, read over the protocol (`None` when it does not answer), is asked
    /// about **before** the inspection rewrites anything. A refused unit is closed
    /// having received reads only, and `None` is returned (#74).
    pub fn open_if(
        api: &hidapi::HidApi,
        layout: &'static Layout,
        mut accept: impl FnMut(Option<&str>) -> bool,
    ) -> Result<Option<Self>, Error> {
        let info = api
            .device_list()
            .find(|d| {
                layout.is_lighting_interface(
                    d.vendor_id(),
                    d.product_id(),
                    d.interface_number(),
                    d.usage_page(),
                    d.usage(),
                )
            })
            .ok_or(Error::NotFound {
                vid: layout.vid,
                pid: layout.pid,
            })?;

        let device = info.open_device(api)?;
        // What a device is asked on opening belongs to its family: a command of
        // another maker's protocol is a guess, not a question.
        Ok(layout
            .lighting
            .inspect(&device, &mut accept)
            .map(|inspection| {
                // The layout outlives the device: unplugged and back, it shows
                // its own lights, not the last frame it was sent.
                layout.lighting.forget_frame();
                Self {
                    device,
                    layout,
                    inspection,
                }
            }))
    }

    pub fn layout(&self) -> &'static Layout {
        self.layout
    }

    /// What the device said about itself when it was opened.
    pub fn inspection(&self) -> &Inspection {
        &self.inspection
    }

    /// Sends a report — **unless** the device declared it does not know it.
    ///
    /// The refusal is what makes the inspection useful beyond a warning: without
    /// it, a command answered `0x05` would still go out on every frame, `hidapi`
    /// would accept it, and the loop would call itself healthy on top of a
    /// keyboard that discards everything. With it, the failure travels up the
    /// write error path the interface already displays. The cost is a lookup in
    /// three entries: nothing is read back.
    fn send(&self, report: &Outgoing) -> Result<(), Error> {
        accepted(&self.inspection, report)?;
        match report.wire {
            Wire::Feature => self.device.send_feature_report(&report.bytes)?,
            Wire::Output => self.device.send_output_report(&report.bytes)?,
            Wire::Write => {
                self.device.write(&report.bytes)?;
            }
        }
        Ok(())
    }

    /// Hands the lighting back to the firmware, where the firmware draws.
    ///
    /// A family whose firmware draws nothing has no such thing: *Off* is then a
    /// black frame, and anything else is refused rather than approximated, so
    /// that nobody believes the device runs an effect it does not.
    pub fn set_effect(&self, id: &str, colours: &[Rgb]) -> Result<(), Error> {
        match effect_report(self.layout, &self.inspection, id, colours)? {
            Some(report) => self.send(&report),
            None => turn_off(self.layout, |report| self.send(report)),
        }
    }

    /// Whether [`Self::set_effect`] has this effect to set, without writing
    /// anything: what runs is stopped before a firmware effect is set, and must
    /// not be for one the device does not have.
    pub fn check_effect(&self, id: &str, colours: &[Rgb]) -> Result<(), Error> {
        effect_report(self.layout, &self.inspection, id, colours).map(|_| ())
    }

    /// The effect the firmware runs now, read back — the same read the inspection
    /// makes on opening. An automation reads it before interrupting a device no
    /// host loop drives, to give that effect back afterwards: nothing else
    /// remembers a firmware effect. `None` for one it cannot describe, and for a
    /// device that runs none.
    pub fn current_effect(&self) -> Result<Option<String>, String> {
        self.layout.lighting.current_effect(&self.device)
    }

    /// Dims the whole device, in whatever reports its family takes.
    ///
    /// A family with no brightness is refused rather than written to: the screen
    /// offers no slider for it, so reaching this is a bug, not a gesture.
    pub fn set_brightness(&self, level: u8) -> Result<(), Error> {
        let reports = self
            .layout
            .lighting
            .brightness(level)
            .ok_or(Error::NoBrightness {
                device: self.layout.name,
            })?;
        for report in reports {
            self.send(&report)?;
        }
        Ok(())
    }

    /// Writes a row segment, for a device addressed that way. The Razer handles
    /// partial writes — verified on hardware.
    pub fn write_row(&self, row: u8, col_start: u8, colors: &[Rgb]) -> Result<(), Error> {
        if row >= self.layout.rows {
            return Err(Error::RowOutOfRange {
                row,
                rows: self.layout.rows,
            });
        }
        match self.layout.lighting.row(row, col_start, colors) {
            Some(report) => self.send(&report),
            None => Err(Error::NoRowWrite {
                device: self.layout.name,
            }),
        }
    }

    /// Pushes a full frame, in whatever reports the device's family takes.
    ///
    /// `frame` must cover the **whole** matrix, including positions without a
    /// physical LED. Sending less leaves a Razer's last rows frozen on their
    /// previous value, and says nothing about the cells a per-key device skips.
    /// Takes the lights back from the firmware before a host effect's first
    /// frame: see [`Lighting::take_over`].
    pub fn take_over(&self) -> Result<(), Error> {
        for report in self.layout.lighting.take_over() {
            self.send(&report)?;
        }
        Ok(())
    }

    pub fn present(&self, frame: &[Rgb]) -> Result<(), Error> {
        let expected = self.layout.led_count();
        assert_eq!(
            frame.len(),
            expected,
            "the frame must cover all {expected} positions of the matrix"
        );
        send_frame(self.layout, frame, |report| self.send(report))
    }
}

/// Refuses a report whose command the device declared it does not know.
fn accepted(inspection: &Inspection, report: &Outgoing) -> Result<(), Error> {
    match report.command {
        Some(command) if inspection.refuses(command) => Err(Error::Refused { command }),
        _ => Ok(()),
    }
}

/// What to send for the firmware effect `id`; `None` for *Off* where the
/// firmware has none, which is a black frame.
fn effect_report(
    layout: &Layout,
    inspection: &Inspection,
    id: &str,
    colours: &[Rgb],
) -> Result<Option<Outgoing>, Error> {
    match layout.lighting.firmware_effect(id, colours) {
        Some(report) => accepted(inspection, &report).map(|()| Some(report)),
        None if id == "hardware:off" => Ok(None),
        None => Err(Error::NoFirmwareEffect {
            device: layout.name,
        }),
    }
}

/// Sends one frame, unless the device's pace drops it. One that did not get
/// through whole is not taken for what the device shows.
fn send_frame(
    layout: &Layout,
    frame: &[Rgb],
    send: impl FnMut(&Outgoing) -> Result<(), Error>,
) -> Result<(), Error> {
    let sent = layout
        .lighting
        .frame(layout, frame)
        .iter()
        .try_for_each(send);
    if sent.is_err() {
        layout.lighting.forget_frame();
    }
    sent
}

/// Turns off a device whose firmware has no *Off*: a black frame, sent even if
/// the last one was black, and once the pace allows it. Nothing is written
/// after it: dropped for following the effect's last frame too closely, it
/// would leave that one lit (#464).
fn turn_off(
    layout: &Layout,
    send: impl FnMut(&Outgoing) -> Result<(), Error>,
) -> Result<(), Error> {
    layout.lighting.forget_frame();
    std::thread::sleep(layout.lighting.frame_wait());
    send_frame(layout, &vec![Rgb::default(); layout.led_count()], send)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The zones of the m18 R1, which take ten frames a second, loaded for one
    /// test alone: the pace is counted per layout.
    fn zones() -> &'static Layout {
        let json = definition::builtin_text("alienware-m18-r1-zones.json").expect("built in");
        definition::load(json).expect("loads")
    }

    /// The reports `write` sends, without their prefix nor the zeros that pad
    /// them, `03 21 00 01 ff ff`.
    fn sent(write: impl FnOnce(&mut dyn FnMut(&Outgoing) -> Result<(), Error>)) -> Vec<String> {
        let mut log = Vec::new();
        write(&mut |report| {
            let end = report.bytes.iter().rposition(|b| *b != 0).unwrap();
            let bytes = report.bytes[1..=end].iter().map(|b| format!("{b:02x}"));
            log.push(bytes.collect::<Vec<_>>().join(" "));
            Ok(())
        });
        log
    }

    /// The three zones in black, from the opening of the image to its closing.
    const ZONES_OFF: [&str; 4] = [
        "03 21 00 01 ff ff",
        "03 23 01 00 03 00 01 02",
        "03 24 00 07 d0 00 fa",
        "03 21 00 03 00 ff",
    ];

    /// *Off* reaches the zones whatever came before: nothing, a frame an
    /// instant ago, a black one.
    #[test]
    fn off_is_never_dropped_by_the_pace() {
        let zones = zones();
        let off = || sent(|send| turn_off(zones, send).unwrap());
        assert_eq!(off(), ZONES_OFF, "the first frame ever");

        std::thread::sleep(zones.lighting.frame_wait());
        let lit = [Rgb::new(255, 0, 0); 3];
        assert_eq!(
            sent(|send| send_frame(zones, &lit, send).unwrap()).len(),
            4,
            "lit"
        );
        assert_eq!(off(), ZONES_OFF, "right after a frame");
        assert_eq!(off(), ZONES_OFF, "again");
    }

    /// A frame cut short by a failed write is sent again, whole, at the next
    /// slot of the pace; one that got through is not.
    #[test]
    fn a_frame_that_failed_is_sent_again() {
        let zones = zones();
        let lit = [Rgb::new(255, 0, 0); 3];
        let mut left = 2;
        let failed = send_frame(zones, &lit, |_| {
            left -= 1;
            if left > 0 {
                return Ok(());
            }
            Err(Error::NoBrightness { device: zones.name })
        });
        assert!(failed.is_err());

        let again = || sent(|send| send_frame(zones, &lit, send).unwrap()).len();
        assert_eq!(again(), 0, "too soon");
        std::thread::sleep(zones.lighting.frame_wait());
        assert_eq!(again(), 4);
        std::thread::sleep(zones.lighting.frame_wait());
        assert_eq!(again(), 0, "unchanged");
    }

    fn inspected(verdict: Verdict) -> Inspection {
        Inspection {
            firmware: Err("not read".into()),
            serial: Err("not read".into()),
            checks: vec![Check {
                command: candeo_protocol::SET_EFFECT,
                name: "effect",
                verdict,
            }],
        }
    }

    /// A firmware effect is known to fail before anything stops for it: one the
    /// family does not have, or one the device refuses.
    #[test]
    fn a_firmware_effect_a_device_lacks_is_refused() {
        let keyboard =
            definition::builtin_layout("razer-deathstalker-v2-pro.json").expect("built in");
        let zones = definition::builtin_layout("alienware-17-r5-zones.json").expect("built in");
        let known = inspected(Verdict::Understood);
        let asked = |layout, inspection: &Inspection, id| {
            effect_report(layout, inspection, id, &[]).map(|r| r.is_some())
        };

        assert!(matches!(asked(keyboard, &known, "hardware:wave"), Ok(true)));
        assert!(matches!(asked(zones, &known, "hardware:off"), Ok(false)));
        assert!(matches!(
            asked(zones, &known, "hardware:wave"),
            Err(Error::NoFirmwareEffect { .. })
        ));
        assert!(matches!(
            asked(keyboard, &inspected(Verdict::Unsupported), "hardware:wave"),
            Err(Error::Refused { .. })
        ));
    }
}
