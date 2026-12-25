#![cfg(not(feature = "charging-logs"))]
use firmware_core::{
    buttons::{BACK, LEFT, LOG_CHORD, Navigation, OK, Page, RIGHT, SNAPSHOT_CHORD},
    charging_log::{self, SECTOR, SECTORS},
    csv_lite::{BLOCK_BYTES, BLOCKS, Confirm, Disk, Recorder, Sectors, Status, owned},
    settings::Settings,
};

use firmware_core::power_history::GraphTrace;
type Flash = [[u8; SECTOR]; SECTORS];
fn slices(f: &Flash) -> Sectors<'_> {
    f.each_ref().map(|s| s.as_slice())
}

fn write(f: &mut Flash, sector: usize, p: usize, words: [u32; 2]) -> bool {
    assert_eq!(p % 8, 0);
    let dst = &mut f[sector][p..p + 8];
    assert_eq!(dst, [255; 8]);
    dst[..4].copy_from_slice(&words[0].to_le_bytes());
    dst[4..].copy_from_slice(&words[1].to_le_bytes());
    true
}

fn sample(r: &mut Recorder, f: &mut Flash, ms: u64, mv: u32, ma: u32) {
    r.sample(ms, mv, ma, |i, p, w| write(f, i, p, w));
}

fn block(disk: &Disk<'_>, n: u32) -> [u8; BLOCK_BYTES] {
    let mut b = [0x5a; BLOCK_BYTES];
    disk.read(n, &mut b);
    b
}

// Read the exported file as a host would, following FAT12; no private
// access to Disk's row encoder or cluster calculations.
fn csv(f: &Flash) -> String {
    let d = Disk::new(slices(f));
    let boot = block(&d, 0);
    assert_eq!(&boot[510..], &[0x55, 0xaa]);
    assert_eq!(&boot[11..14], &[0, 2, 1]);
    let fat_len = u16::from_le_bytes([boot[22], boot[23]]) as u32;
    let fat: Vec<_> = (1..=fat_len)
        .flat_map(|i| {
            let b = block(&d, i);
            assert_eq!(b, block(&d, i + fat_len));
            b
        })
        .collect();
    assert_eq!(&fat[..3], &[0xf8, 255, 255]);
    let root = 1 + u32::from(boot[16]) * fat_len;
    let b = block(&d, root);
    assert_eq!(&b[32..43], b"MEDIDAS CSV");
    assert_eq!(b[43] & 1, 1);
    let length = u32::from_le_bytes(b[60..64].try_into().unwrap()) as usize;
    let mut c = u16::from_le_bytes([b[58], b[59]]) as usize;
    let mut bytes = Vec::new();
    while c < 0xff8 {
        assert!(c >= 2 && bytes.len() < length);
        bytes.extend(block(&d, root + 1 + (c - 2) as u32));
        let p = c * 3 / 2;
        c = (u16::from_le_bytes([fat[p], fat[p + 1]]) >> (4 * (c % 2))) as usize & 4095;
    }
    assert!(bytes[length..].iter().all(|&b| b == 0));
    assert_eq!(block(&d, BLOCKS - 1), [0; 512]);
    assert_eq!(block(&d, BLOCKS), [0; 512]);
    bytes.truncate(length);
    String::from_utf8(bytes).unwrap()
}

#[test]
fn excel_csv_has_real_time_and_matches_display_power() {
    let mut f = [[255; SECTOR]; SECTORS];
    let mut r = Recorder::default();
    assert!(Disk::new(slices(&f)).empty());
    r.toggle(555, slices(&f));
    sample(&mut r, &mut f, 600, 5096, 22);
    sample(&mut r, &mut f, 3554, 5002, 2);
    sample(&mut r, &mut f, 3620, 4998, 0);
    sample(&mut r, &mut f, 9750, 20000, 3250);
    r.toggle(9900, slices(&f));
    assert!(r.status == Status::Saved);
    sample(&mut r, &mut f, 15000, 1, 1);
    let content = csv(&f);
    assert_eq!(
        content,
        "Tiempo_s;Voltaje_V;Corriente_A;Potencia_W\r\n00000;05,096;00,022;0000,112\r\n00003;05,000;00,001;0000,005\r\n00009;20,000;03,250;0065,000\r\n"
    );
    let saved = Disk::new(slices(&f));
    assert_eq!(
        saved.curve(GraphTrace::Voltage).collect::<Vec<_>>(),
        [(0, 5096), (3, 5000), (9, 20000)]
    );
    assert_eq!(
        saved.curve(GraphTrace::Current).collect::<Vec<_>>(),
        [(0, 22), (3, 1), (9, 3250)]
    );
    assert_eq!(
        saved.curve(GraphTrace::Power).collect::<Vec<_>>(),
        [(0, 112), (3, 5), (9, 65000)]
    );
    let mut reboot = Recorder::default();
    reboot.toggle(0, slices(&f));
    assert!(reboot.status == Status::Saved);
    sample(&mut reboot, &mut f, 9000, 5, 5);
    assert_eq!(content, csv(&f));
}

#[test]
fn rows_average_every_reading_since_the_last_row() {
    let mut f = [[255; SECTOR]; SECTORS];
    let mut r = Recorder::default();
    r.toggle(0, slices(&f));
    // 0.4 s of every second at 2 A. A single reading per row would save
    // either 2 A or nothing.
    for ms in (0..=9000).step_by(100) {
        let on = ms % 1000 < 400;
        let (mv, ma) = if on { (4900, 2000) } else { (5000, 0) };
        sample(&mut r, &mut f, ms, mv, ma);
    }
    let disk = Disk::new(slices(&f));
    let current: Vec<_> = disk.curve(GraphTrace::Current).collect();
    assert_eq!(current, [(0, 2000), (3, 800), (6, 800), (9, 800)]);
    let voltage: Vec<_> = disk.curve(GraphTrace::Voltage).collect();
    assert_eq!(voltage, [(0, 4900), (3, 4960), (6, 4960), (9, 4960)]);
}

#[test]
fn an_outage_marks_the_recording_and_never_mixes_both_sides() {
    let mut f = [[255; SECTOR]; SECTORS];
    let mut r = Recorder::default();
    assert!(!r.stalled(60_000));
    r.toggle(1000, slices(&f));
    assert!(!r.stalled(2000));
    assert!(r.stalled(2001));
    for ms in (1000..=5000).step_by(100) {
        sample(&mut r, &mut f, ms, 9000, 3000);
        assert!(!r.stalled(ms));
    }
    assert!(r.stalled(12_000));
    // The 9 V readings taken since the last row end with the outage.
    for ms in (12_900..=13_000).step_by(100) {
        sample(&mut r, &mut f, ms, 5000, 100);
        assert!(!r.stalled(ms));
    }
    let disk = Disk::new(slices(&f));
    assert_eq!(
        disk.curve(GraphTrace::Voltage).collect::<Vec<_>>(),
        [(0, 9000), (3, 9000), (11, 5000), (12, 5000)]
    );
    r.toggle(13_100, slices(&f));
    assert!(r.status == Status::Saved && !r.stalled(60_000));
}

#[test]
fn fills_all_sectors_without_wrap_and_reads_straddling_rows() {
    let mut f = [[255; SECTOR]; SECTORS];
    let mut r = Recorder::default();
    r.toggle(0, slices(&f));
    for n in 0..=5115 {
        sample(&mut r, &mut f, n * 3000, 5000, n as u32);
    }
    assert!(r.status == Status::Full);
    let s = csv(&f);
    assert_eq!(s.lines().count(), 5116);
    let disk = Disk::new(slices(&f));
    assert!(
        disk.curve(GraphTrace::Power)
            .eq((0..5115_u16).map(|i| (i * 3, u32::from(i) * 5)))
    );
    for (n, row) in s.lines().skip(1).enumerate() {
        let w = n * 5;
        assert_eq!(
            row,
            format!(
                "{:05};05,000;{:02},{:03};{:04},{:03}",
                n * 3,
                n / 1000,
                n % 1000,
                w / 1000,
                w % 1000
            )
        );
    }
}

#[test]
fn interrupted_writes_keep_prior_rows_and_do_not_create_phantom_samples() {
    for cut in 0..8 {
        let mut f = [[255; SECTOR]; SECTORS];
        let mut r = Recorder::default();
        r.toggle(0, slices(&f));
        sample(&mut r, &mut f, 0, 5000, 2000);
        r.sample(3000, 9000, 1500, |i, p, w| {
            write(&mut f, i, p, w);
            f[i][p + cut..p + 8].fill(255);
            false
        });
        assert!(r.status == Status::Failed);
        assert_eq!(csv(&f).lines().count(), 2);
        let disk = Disk::new(slices(&f));
        assert!(disk.curve(GraphTrace::Power).eq([(0, 10000)]));
        r.toggle(5000, slices(&f));
        assert!(r.status == Status::Saved);
    }
}

#[test]
fn skips_full_logger_unknown_and_torn_headers() {
    let mut f = [[255; SECTOR]; SECTORS];
    for (n, word) in charging_log::header(1, 1, false).into_iter().enumerate() {
        f[0][n * 4..n * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    f[1][200] = 0;
    f[2][..4].copy_from_slice(b"XCV1");
    let old = f;
    let mut r = Recorder::default();
    r.toggle(0, slices(&f));
    sample(&mut r, &mut f, 0, 80000, 17000);
    assert_eq!(&f[..3], &old[..3]);
    assert!(csv(&f).contains("80,000;17,000;1360,000"));
    assert_eq!(
        core::array::from_fn::<_, SECTORS, _>(|i| owned(&f[i], i)),
        [false, false, false, true, false]
    );
    assert!(!owned(&f[3], 4));
    let mut other = Recorder::default();
    other.toggle(0, slices(&[[0; SECTOR]; SECTORS]));
    assert!(other.status == Status::Occupied);
}

#[test]
fn saved_graph_survives_loss_of_recorder_and_ignores_invalid_first_row() {
    let mut f = [[255; SECTOR]; SECTORS];
    {
        let mut r = Recorder::default();
        r.toggle(0, slices(&f));
        sample(&mut r, &mut f, 0, 99999, 32767);
        sample(&mut r, &mut f, 65535000, 5000, 0);
    }
    let before = f;
    let disk = Disk::new(slices(&f));
    assert!(
        disk.curve(GraphTrace::Voltage)
            .eq([(0, 99999), (65535, 5000)])
    );
    assert!(
        disk.curve(GraphTrace::Power)
            .eq([(0, 99999_u32 * 32767 / 1000), (65535, 0)])
    );
    assert_eq!(f, before);
    f[0][12..16].fill(0xff);
    let broken = Disk::new(slices(&f));
    assert!(broken.empty());
    assert_eq!(broken.curve(GraphTrace::Power).next(), None);
}

#[test]
fn erase_requires_release_then_two_seconds_of_ok_alone() {
    for key in [OK, SNAPSHOT_CHORD, LOG_CHORD] {
        let mut c = Confirm::default();
        for _ in 0..300 {
            assert_eq!(c.poll(key), None);
        }
    }
    for cancel in [0, BACK, RIGHT, LEFT, LOG_CHORD] {
        let mut c = Confirm::default();
        for _ in 0..10 {
            assert_eq!(c.poll(0), None);
        }
        for _ in 0..199 {
            assert_eq!(c.poll(OK), None);
        }
        let mut accept = c;
        assert_eq!(accept.poll(OK), Some(true));
        assert_eq!(c.poll(cancel), Some(false));
    }
}

#[test]
fn toggle_fires_once_only_after_half_a_second_without_changing_settings() {
    let mut nav = Navigation::<false>::for_build(Page::default(), Settings::default());
    for n in 1..=200 {
        let (input, command) = nav.update(LOG_CHORD);
        assert_eq!(input.csv_toggle, u8::from(n >= 50));
        assert_eq!(input.settings, Settings::default());
        assert!(command.is_none());
    }
    for _ in 0..80 {
        assert_eq!(nav.update(LEFT).0.csv_toggle, 1);
    }
    nav.update(0);
    for _ in 0..50 {
        nav.update(LOG_CHORD);
    }
    assert_eq!(nav.update(0).0.csv_toggle, 2);
}
