//! Lite recording runs only in the meter task. USB export and explicit
//! clearing are separate boots, before any measurement or PD task starts.
use crate::{
    bus::{I2C3, read_meter},
    flash, framebuffer, ina226, panel,
    render::{self, Canvas, Frame},
    ui,
};
use embassy_time::{Instant, Timer};
use firmware_core::{
    charging_log::SECTORS,
    csv_lite::{self as format, Recorder, Status},
};
use hc32f460_hal::gpio::{self, InputPin, Port};

const START: usize = firmware_image::LOGGER_UPPER_END as usize;
const END: usize = START + SECTORS * flash::SECTOR;
const _: () = assert!(
    flash::SECTOR == firmware_core::charging_log::SECTOR && START == 0x64000 && END == 0x6e000
);

fn sectors() -> format::Sectors<'static> {
    // SAFETY: private views into the reserved log sectors. No slice is
    // retained across programming or erase. USB export never starts a writer.
    core::array::from_fn(|i| unsafe {
        core::slice::from_raw_parts((START + i * flash::SECTOR) as *const u8, flash::SECTOR)
    })
}

/// Only called synchronously from the one meter task. No flash references
/// survive this frame or overlap the writer's next sample.
pub fn draw_saved(
    canvas: &mut Canvas<'_>,
    header: &ui::Header<'_>,
    trace: firmware_core::power_history::GraphTrace,
) {
    ui::draw_csv_curve(canvas, header, &format::Disk::new(sectors()), trace);
}

fn commit(index: usize, offset: usize, words: [u32; 2]) -> bool {
    if index >= SECTORS || !offset.is_multiple_of(8) || offset > flash::SECTOR - 8 {
        return false;
    }
    let base = START + index * flash::SECTOR;
    // Refuse to claim nonempty sectors or write outside our own header.
    let allowed = if offset == 0 {
        firmware_core::charging_log::sector_free(sectors(), index)
    } else {
        format::owned(sectors()[index], index)
    };
    allowed
        && flash::program_blank(base, base + offset, &words[..1])
        && flash::program_blank(base, base + offset + 4, &words[1..])
}

#[derive(Default)]
pub struct Writer {
    recorder: Recorder,
    toast_until: u64,
}

impl Writer {
    pub fn toggle(&mut self, now: u64) {
        self.recorder.toggle(now, sectors());
        self.toast_until = now + 2500;
    }

    pub async fn sample(&mut self, now: u64, mv: u32, ma: u32) -> bool {
        if self.recorder.status != Status::Recording {
            return false;
        }
        // Between rows a reading only joins the average. To save a row, as
        // with the full logger, the last frame DMA is complete and no I2C
        // transaction can begin during the short word-program operations.
        let _bus = if self.recorder.due(now) {
            Some(I2C3.lock().await)
        } else {
            None
        };
        self.recorder.sample(now, mv, ma, commit);
        if self.recorder.status == Status::Recording {
            return false;
        }
        self.toast_until = now + 4000;
        true
    }

    pub fn overlay(&self, canvas: &mut Canvas<'_>, overview: bool, now: u64) {
        let status = self.recorder.status;
        if status == Status::Recording {
            ui::logger::csv_recording(canvas, overview, self.recorder.stalled(now));
        }
        if now < self.toast_until {
            ui::logger::draw_toast(
                canvas,
                match status {
                    Status::Idle => "NO SAMPLE",
                    Status::Recording => "REC CSV  3s",
                    Status::Saved => "CSV SAVED - EXPORT FIRST",
                    Status::Full => "CSV FULL - EXPORT",
                    Status::Occupied => "NO FREE CSV SECTOR",
                    Status::Failed => "CSV WRITE FAILED",
                },
            );
        }
    }
}

async fn permitted() -> bool {
    let v = read_meter(ina226::BUS_VOLTAGE).await;
    gpio::read_port(Port::C) & (1 << crate::MODE_SLIDER_PIN) != 0
        && v.map(ina226::bus_millivolts)
            .is_some_and(|mv| (4400..=5500).contains(&mv))
}

async fn notice(title: &str, detail: &str) -> bool {
    let fb = framebuffer();
    // SAFETY: no meter task runs on this boot. Every previous flush completed.
    unsafe {
        let frame = &mut *fb.cast::<Frame>();
        render::clear(frame);
        ui::logger::csv_notice(&mut Canvas(frame, None), title, detail);
        panel::flush(fb, panel::Orientation::Normal).await
    }
}

fn keys(pins: &[InputPin; 4]) -> u8 {
    pins.iter()
        .enumerate()
        .fold(0, |mask, (i, pin)| mask | (u8::from(pin.is_low()) << i))
}

async fn clear(pins: &[InputPin; 4]) {
    if !notice("ERASE MEDIDAS.CSV?", "Release keys, hold OK 2s").await {
        return;
    }
    // Never let the boot chord itself count as confirmation. Any other
    // button, a short hold or timeout cancels without touching flash.
    let deadline = Instant::now() + embassy_time::Duration::from_secs(20);
    let mut hold = format::Confirm::default();
    while Instant::now() < deadline {
        Timer::after_millis(10).await;
        match hold.poll(keys(pins)) {
            Some(true) => {
                let mut cleared = false;
                for i in 0..SECTORS {
                    if !format::owned(sectors()[i], i) {
                        continue;
                    }
                    if !permitted().await {
                        notice("CLEAR STOPPED", "Need OFF/PASS and 5 V").await;
                        return;
                    }
                    let base = START + i * flash::SECTOR;
                    let erase = core::hint::black_box(
                        flash::erase_sector as unsafe extern "C" fn(u32) -> u32,
                    );
                    // SAFETY: only exact, owned CSV headers within [START, END).
                    // No tasks, flash slices, DMA, I2C or USB active. RAM eraser.
                    let errors = cortex_m::interrupt::free(|_| unsafe { erase(base as u32) });
                    if errors != 0 || !flash::blank(base) {
                        notice("CLEAR FAILED", "Unplug meter").await;
                        return;
                    }
                    cleared = true;
                }
                notice(
                    if cleared { "CSV CLEARED" } else { "NO CSV" },
                    "Unplug meter",
                )
                .await;
                return;
            }
            Some(false) => break,
            None => (),
        }
    }
    notice("CANCELLED", "Unplug meter").await;
}

pub async fn boot(hclk: u32, pins: &[InputPin; 4], erase: bool, ready: bool) {
    if !permitted().await {
        if ready {
            notice("CSV BLOCKED", "Need OFF/PASS and 5 V").await;
        }
        return;
    }
    if erase {
        if ready {
            clear(pins).await;
        }
        return;
    }
    let disk = format::Disk::new(sectors());
    if ready {
        notice(
            "USB CSV EXPORT",
            if disk.empty() {
                "No CSV data"
            } else {
                "Copy MEDIDAS.CSV to PC"
            },
        )
        .await;
    }
    if permitted().await {
        // SAFETY: exclusive export boot, USB pins are unclaimed.
        unsafe { crate::usb_export::run(hclk, disk) };
    }
}
