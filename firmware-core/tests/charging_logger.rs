use firmware_core::{charging_log as storage, selective_log};

#[test]
fn brief_dip_or_reverse_current_spike_survives_a_quiet_average() {
    use selective_log::{Summary, Window};
    let mut w = Window::default();
    let steady = (5000, -1000);
    for at in (0..1000).step_by(100) {
        assert!(w.observe(at, Some(steady)).is_none());
    }
    let baseline = w.observe(1000, Some((4600, -1000))).unwrap();
    assert!(baseline.keep(None));
    for at in (1100..2000).step_by(100) {
        w.observe(at, Some(steady));
    }
    let dip = w.observe(2000, Some((5000, -1500))).unwrap();
    assert_eq!(
        dip,
        Summary {
            at: 1900,
            avg_mv: 4960,
            avg_ma: -1000,
            min_mv: 4600,
            peak_ma: -1000
        }
    );
    assert!(dip.keep(Some(baseline)));
    for at in (2100..3000).step_by(100) {
        w.observe(at, Some(steady));
    }
    let spike = w.observe(3000, None).unwrap();
    assert_eq!((spike.avg_ma, spike.peak_ma), (-1050, -1500));
    assert!(spike.keep(Some(baseline)));
    assert!(w.observe(9000, None).is_none());
    w.observe(9100, Some((5000, i16::MIN)));
    assert_eq!(w.finish().unwrap().peak_ma, i16::MIN);
    assert!(w.finish().is_none());
    assert!(
        !Summary {
            at: baseline.at + 59_999,
            ..baseline
        }
        .keep(Some(baseline))
    );
    assert!(
        Summary {
            at: baseline.at + 60_000,
            ..baseline
        }
        .keep(Some(baseline))
    );
}

#[test]
fn only_exact_complete_sop_routine_is_suppressed() {
    for id in 0..8u32 {
        for role in [0, 0x20, 0x100, 0x120] {
            let h = (7 << 16) | (id << 9) | role;
            assert!(selective_log::routine(&[h | 1]));
            for payload in [0x0003_8002, 0x0004_8002] {
                assert!(selective_log::routine(&[h | 0x9010, payload]));
            }
        }
    }
    for sop in 0..7 {
        assert!(!selective_log::routine(&[(sop << 16) | 1]));
        assert!(!selective_log::routine(&[
            (sop << 16) | 0x9010,
            0x0003_8002
        ]));
    }
    for words in [
        vec![],
        vec![0x70001, 0],
        vec![0x71001],
        vec![0x79010],
        vec![0x79010, 0x0003_8003],
        vec![0x79010, 0x0003_8002, 0],
        vec![0x70003],
        vec![0x70006],
        vec![0x72009, 1, 2],
        vec![0x7700f, 1, 2, 3, 4, 5, 6, 7],
    ] {
        assert!(!selective_log::routine(&words), "{words:X?}");
    }
}

fn put(dst: &mut [u8], record: [u32; 4]) {
    for (b, w) in dst.as_chunks_mut::<4>().0.iter_mut().zip(record) {
        b.copy_from_slice(&w.to_le_bytes());
    }
}

fn layout(disk: &storage::Disk<'_>) -> (u32, u32, u32, u32) {
    let mut block = [0; storage::BLOCK_BYTES];
    disk.read(0, &mut block);
    assert_eq!(&block[54..62], b"FAT12   ");
    let cluster_blocks = u32::from(block[13]);
    let fat = u32::from(u16::from_le_bytes([block[14], block[15]]));
    let root = fat + u32::from(block[16]) * u32::from(u16::from_le_bytes([block[22], block[23]]));
    let root_blocks = (u16::from_le_bytes([block[17], block[18]]) as usize * 32)
        .div_ceil(storage::BLOCK_BYTES) as u32;
    (fat, root, root + root_blocks, cluster_blocks)
}

fn export(disk: &storage::Disk<'_>, name: &[u8; 11]) -> Vec<u8> {
    let mut block = [0; storage::BLOCK_BYTES];
    let (fat, root, data, cluster_blocks) = layout(disk);
    let (mut cluster, size) = (root..data)
        .find_map(|lba| {
            disk.read(lba, &mut block);
            let entry = block
                .as_chunks::<32>()
                .0
                .iter()
                .find(|e| &e[..11] == name)?;
            Some((
                u32::from(u16::from_le_bytes([entry[26], entry[27]])),
                u32::from_le_bytes(entry[28..32].try_into().unwrap()) as usize,
            ))
        })
        .unwrap_or_else(|| panic!("file not found: {name:?}"));
    let mut remaining = size.div_ceil(storage::BLOCK_BYTES) as u32;
    let mut reader = disk.reader();
    let mut bytes = Vec::with_capacity(size);
    while remaining != 0 {
        assert!((2..0xff8).contains(&cluster));
        let first = data + (cluster - 2) * cluster_blocks;
        assert!(first + cluster_blocks <= storage::BLOCKS);
        let count = remaining.min(cluster_blocks);
        for lba in first..first + count {
            reader.read(lba, &mut block);
            bytes.extend_from_slice(&block);
        }
        remaining -= count;
        let offset = cluster as usize * 3 / 2;
        let [lo, hi] = [offset, offset + 1].map(|i| {
            let lba = fat + (i / storage::BLOCK_BYTES) as u32;
            assert!(lba < root);
            disk.read(lba, &mut block);
            block[i % storage::BLOCK_BYTES]
        });
        cluster = (u32::from(u16::from_le_bytes([lo, hi])) >> (cluster % 2 * 4)) & 0xfff;
    }
    assert_eq!(cluster, 0xfff);
    bytes.truncate(size);
    bytes
}

// Protect the journal tags, signed CSV fields, and session splitting on tail reuse.
#[test]
fn journal_round_trips_to_read_only_disk() {
    let mut vi = [0xff; storage::SECTOR];
    let mut pd = [0xff; storage::SECTOR];
    let blank = [0xff; storage::SECTOR];
    let row = storage::extrema_record(990, 5010, -125, 4700, -832);
    assert_eq!(
        storage::valid_record(&row.map(u32::to_le_bytes).concat()),
        Some([990, 0xff83_1392, 0xfcc0_125c,])
    );
    put(&mut vi[..16], storage::header(1, 0, false));
    put(&mut vi[16..32], row);
    put(&mut vi[32..48], storage::session_marker(2));
    put(
        &mut vi[48..64],
        storage::extrema_record(50, 5000, 11, 4990, 11),
    );
    put(&mut pd[..16], storage::header(2, 0, true));
    // Two compressed blocks: short and long entries, a multi-word packet,
    // a skipped ID, a long gap, a loss count, and a later session.
    let mut at = storage::HEADER;
    for (session, packets) in [
        (
            2,
            &[
                (71, 1 << 8, &[0x70003][..]),
                (90, 3 << 8, &[0x71282, 0x6303_5441]),
                (90, 8, &[2]),
                (90_000, (4 << 8) | 9, &[1]),
            ][..],
        ),
        (3, &[(5, 1 << 8, &[0x77000, 1, 2, 3, 4, 5, 6, 7][..])]),
    ] {
        let mut block = storage::PdBlock::new(session);
        for &(time, tag, words) in packets {
            assert!(block.push(time, tag, words));
        }
        let mut out = [0; storage::PD_BLOCK_WORDS];
        let len = block.seal(&mut out).unwrap();
        for w in &out[..len] {
            pd[at..at + 4].copy_from_slice(&w.to_le_bytes());
            at += 4;
        }
    }
    assert_eq!(&vi[..4], b"XSL2");
    assert_eq!(&pd[..4], b"XSP2");
    assert_eq!(storage::latest_session(&vi), 2);
    assert_eq!(storage::latest_session(&pd), 3);
    assert_eq!(storage::reusable_tail(&vi), Some(3));
    assert_eq!(storage::pd_tail(&pd), Some(at));
    // Older XSP1 sectors are reported and cleared, but not exported.
    let mut old = blank;
    put(
        &mut old[..16],
        storage::record(u32::from_le_bytes(*b"XSP1"), 1, 0),
    );
    put(&mut old[16..32], storage::record(71, 256, 0x70003));
    assert!(storage::legacy(&old));
    let sectors: [&[u8]; storage::SECTORS] = [&vi, &pd, &old, &blank, &blank];
    let recovery = storage::recover(sectors);
    assert_eq!(recovery.latest, 3);
    assert_eq!(recovery.vi, Some((0, 3)));
    assert_eq!(recovery.pd, Some((1, at)));
    let disk = storage::Disk::new(sectors);
    let vi_header =
        "session,elapsed_ms,avg_voltage_mV,avg_current_mA,min_voltage_mV,peak_current_mA\r\n";
    assert_eq!(
        export(&disk, b"VI000102CSV"),
        format!("{vi_header}0000000001,0000000990,05010,-00125,04700,-00832\r\n").as_bytes()
    );
    assert_eq!(
        export(&disk, b"VI000202CSV"),
        format!("{vi_header}0000000002,0000000050,05000,+00011,04990,+00011\r\n").as_bytes()
    );
    let pd_header = "session,elapsed_ms,event_tag,raw_u32\r\n";
    assert_eq!(
        String::from_utf8(export(&disk, b"PD000201CSV")).unwrap(),
        format!(
            "{pd_header}0000000002,0000000071,0000000256,00000458755\r\n\
             0000000002,0000000090,0000000768,00000463490\r\n\
             0000000002,0000000090,0000000769,01661162561\r\n\
             0000000002,0000000090,0000000008,00000000002\r\n\
             0000000002,0000090000,0000001033,00000000001\r\n"
        )
    );
    let pd3 = String::from_utf8(export(&disk, b"PD000301CSV")).unwrap();
    assert!(pd3.starts_with(&format!(
        "{pd_header}0000000003,0000000005,0000000256,00000487424\r\n\
         0000000003,0000000005,0000000257,00000000001\r\n"
    )));
    assert!(pd3.ends_with("0000000003,0000000005,0000000263,00000000007\r\n"));
    let status = export(&disk, b"STATUS  TXT");
    assert!(status.starts_with(b"LOG STORAGE\r\nFREE SECTORS: 2/5"));
    assert!(status.windows(7).any(|w| w == b"PD OLD "));
    let raw = export(&disk, b"STORAGE BIN");
    assert_eq!(raw, [&vi[..], &pd, &old, &blank, &blank].concat());
    assert_eq!(
        storage::clear_mask([&vi, &pd, &old, &blank, &blank]),
        [true, true, true, false, false]
    );
}

// Regression: the compressed journal can expand past the old 256 KiB
// volume. All file chains, including raw storage at the end, must still fit.
#[test]
fn full_compressed_pd_journal_fits_on_the_export_disk() {
    let mut sectors = [[0xff; storage::SECTOR]; storage::SECTORS];
    put(&mut sectors[0], storage::header(1, 0, false));
    put(
        &mut sectors[0][storage::HEADER..],
        storage::extrema_record(1000, 5000, 0, 5000, 0),
    );
    let mut packet = 1;
    for (segment, sector) in sectors.iter_mut().enumerate().skip(1) {
        put(sector, storage::header(1, segment as u32, true));
        let mut at = storage::HEADER;
        loop {
            let mut pd = storage::PdBlock::new(1);
            let mut next = packet;
            loop {
                // Repeated source capabilities with five PDOs and rolling PD message IDs.
                let words = [
                    0x751a1 | ((next % 8) << 9),
                    0x00019096,
                    0x0002d096,
                    0x0003c096,
                    0x0004b096,
                    0x00064096,
                ];
                if !pd.push(next * 1000, next << 8, &words) {
                    break;
                }
                next += 1;
            }
            let mut words = [0; storage::PD_BLOCK_WORDS];
            let len = pd.seal(&mut words).unwrap();
            let end = at + 4 * len;
            if end > storage::SECTOR {
                break;
            }
            for (dst, word) in sector[at..end].as_chunks_mut::<4>().0.iter_mut().zip(words) {
                *dst = word.to_le_bytes();
            }
            at = end;
            packet = next;
        }
    }
    let disk = storage::Disk::new(sectors.each_ref().map(|sector| &sector[..]));
    let pd = export(&disk, b"PD000101CSV");
    assert!(pd.len() > 256 * 1024);
    // The first file is PD, followed by VI. A host can reread a split row,
    // jump past a compressed block, switch files, and seek backwards.
    let (_, _, first, cluster_blocks) = layout(&disk);
    let blocks = pd.len().div_ceil(storage::BLOCK_BYTES) as u32;
    let vi = blocks.next_multiple_of(cluster_blocks);
    let mut reader = disk.reader();
    for offset in [0, 1, 1, blocks - 1, 0, vi, 1, 2, 0] {
        let mut expected = [0; storage::BLOCK_BYTES];
        let mut actual = [0; storage::BLOCK_BYTES];
        disk.read(first + offset, &mut expected);
        reader.read(first + offset, &mut actual);
        assert_eq!(actual, expected, "data block {offset}");
    }
    assert_eq!(
        pd.split(|&byte| byte == b'\n').count() - 2,
        (packet - 1) as usize * 6
    );
    assert!(export(&disk, b"VI000102CSV").ends_with(b"05000,+00000,05000,+00000\r\n"));
    assert!(export(&disk, b"STATUS  TXT").starts_with(b"LOG STORAGE\r\n"));
    assert_eq!(export(&disk, b"STORAGE BIN"), sectors.as_flattened());
}

// Clear must not erase old formats, foreign payloads, or partly written headers.
#[test]
fn clear_only_selects_valid_logger_headers() {
    let blank = [0xff; storage::SECTOR];
    let mut vi = blank;
    let mut pd = blank;
    let mut torn = blank;
    let mut foreign = blank;
    put(&mut vi[..storage::HEADER], storage::header(1, 0, false));
    put(&mut pd[..storage::HEADER], storage::header(1, 1, true));
    put(
        &mut torn[..storage::HEADER - 4],
        storage::header(2, 0, false),
    );
    foreign[storage::SECTOR - 1] = 0;
    let mut old = vi;
    old[..4].copy_from_slice(b"XSL1");
    assert_eq!(
        storage::clear_mask([&vi, &pd, &torn, &foreign, &old]),
        [true, true, false, false, false]
    );
}

// A power cut before the checksum must seal the sector, even if a later slot is valid.
#[test]
fn torn_record_exports_only_committed_prefix() {
    let mut vi = [0xff; storage::SECTOR];
    let blank = [0xff; storage::SECTOR];
    put(&mut vi[..16], storage::header(1, 1, false));
    put(
        &mut vi[16..32],
        storage::extrema_record(10, 5000, 0, 5000, 0),
    );
    put(&mut vi[32..44], storage::session_marker(2));
    put(
        &mut vi[48..64],
        storage::extrema_record(11, 5001, 1, 5001, 1),
    );
    assert_eq!(storage::committed_slots(&vi), 1);
    assert_eq!(storage::latest_session(&vi), 1);
    assert_eq!(storage::reusable_tail(&vi), None);
    // A torn newest segment must not cause a write into an older one.
    let mut earlier = blank;
    put(&mut earlier, storage::header(1, 0, false));
    let recovery = storage::recover([&vi, &earlier, &blank, &blank, &blank]);
    assert_eq!(recovery.latest, 1);
    assert_eq!(recovery.vi, None);
    let disk = storage::Disk::new([&vi, &blank, &blank, &blank, &blank]);
    assert_eq!(
        export(&disk, b"VI000102CSV").split(|&b| b == b'\n').count(),
        3
    );
}

// Protect the XSN1 snapshot format the PC tool reads from STORAGE.BIN, and
// keep snapshot sectors out of the recording sessions.
#[test]
fn snapshot_round_trips_through_storage_without_a_session() {
    use firmware_core::snapshot::{Entry, Saved, Snapshot, TRUNCATED};
    let mut lines = [[b' '; 24]; 8];
    lines[0][..7].copy_from_slice(b"CHARGER");
    lines[2][..9].copy_from_slice(b"5V  3.00A");
    let mut snapshot = Snapshot::EMPTY;
    snapshot.start(1, 0, 3, 42, "0.13.1");
    snapshot.text(-3, 131, 0xffff, (6, 11), 2, "OK done");
    // Enough sections to need several chunks and to be cut.
    for _ in 0..200 {
        snapshot.section(&lines);
    }
    let mut sector = [0xff; storage::SECTOR];
    put(&mut sector, storage::snapshot_header(0));
    let mut at = storage::HEADER;
    for (index, raw) in snapshot.chunks(storage::PD_BLOCK).enumerate() {
        let mut block = [0; storage::PD_BLOCK_WORDS];
        let len = storage::seal_snapshot(raw, index as u32, &mut block).unwrap();
        for (b, w) in sector[at..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&block[..len])
        {
            *b = w.to_le_bytes();
        }
        at += 4 * len;
    }
    assert_eq!(storage::snapshot_tail(&sector), Some(at));
    assert_eq!(storage::latest_session(&sector), 0);

    let mut raw = Vec::new();
    for (index, packed) in storage::snapshot_chunks(&sector) {
        let mut out = [0; storage::PD_BLOCK + 1];
        assert_eq!(index, raw.len() / storage::PD_BLOCK);
        raw.extend_from_slice(storage::unpack(packed, &mut out).unwrap());
    }
    let saved = Saved::parse(&raw).unwrap();
    assert_eq!((saved.page, saved.top, saved.uptime_s), (1, 3, 42));
    assert_eq!(saved.version, b"0.13.1");
    assert_ne!(saved.flags & TRUNCATED, 0);
    let rows: Vec<_> = saved.rows().take(2).collect();
    assert_eq!(rows, [(true, &b"CHARGER"[..]), (false, &b"5V  3.00A"[..])]);
    let texts: Vec<_> = saved
        .texts()
        .map(|t| (t.x, t.y, t.color, t.font, t.align, t.text))
        .collect();
    assert_eq!(texts, [(-3, 131, 0xffff, (6, 11), 2, &b"OK done"[..])]);
    // A cut snapshot keeps only whole entries.
    let entries = saved.entries().count();
    assert_eq!(entries, 1 + saved.rows().count());
    assert!(matches!(
        saved.entries().last(),
        Some(Entry::Row(_, b"CHARGER" | b"5V  3.00A"))
    ));

    let blank = [0xff; storage::SECTOR];
    let disk = storage::Disk::new([&sector, &blank, &blank, &blank, &blank]);
    let mut block = [0; storage::BLOCK_BYTES];
    disk.read(0, &mut block);
    let root = u32::from(u16::from_le_bytes([block[14], block[15]]))
        + u32::from(block[16]) * u32::from(u16::from_le_bytes([block[22], block[23]]));
    disk.read(root, &mut block);
    assert_eq!(&block[32..43], b"STATUS  TXT");
}
