// VODKA Continued, 2026-12-27. Cover exact fits and full cache queue behavior.
// VODKA Continued, 2026-12-27. Check a smaller launch limit preserves valid texture records.
use super::super::files::tests::{Folder, bytes};
use super::*;

fn key(i: u32) -> Key {
    let mut key = [7; KEY];
    key[..4].copy_from_slice(&i.to_le_bytes());
    Key(key)
}

fn new(i: u32, n: usize) -> New {
    New::of(key(i), &format!("g:\\{i}.x"), &bytes(n, i))
}

fn there(store: &Store, i: u32, n: usize) -> bool {
    let mut out = vec![0; n + 5];
    let got = store.get(&key(i), &format!("g:\\{i}.x"), &mut out, &mut Vec::new());
    got.is_some_and(|got| got == n && out[..n] == bytes(n, i) && out[n..] == [0; 5])
}

/// Those kept by the versions before this one are still good: both files begin as they did.
#[test]
fn the_files_begin_as_they_always_did() {
    let known = "6c617270206473746f726167650000008a35770443ef2dee53f75ab9e21b3e6d5a159a54732db122db60b2a6f305805f";
    assert_eq!(start().iter().map(|byte| format!("{byte:02x}")).collect::<String>(), known);
}

#[test]
fn what_is_kept_is_there_the_next_time() {
    let folder = Folder::new("kept");
    let most = 1 << 20;
    {
        let store = Store::open(&folder.0, most).unwrap();
        assert!(!there(&store, 1, 1000));
        store.write(&[new(1, 1000), new(2, 70_000), new(1, 1000)]).unwrap();
        store.write(&[new(3, 0), new(2, 70_000)]).unwrap();
        assert!(there(&store, 1, 1000) && there(&store, 2, 70_000) && there(&store, 3, 0) && !there(&store, 4, 10));
        assert_eq!(store.new.load(Relaxed), 3);
        // Another name, or too little room: not that one.
        assert_eq!(store.get(&key(2), "g:\\2.x", &mut [0; 100], &mut Vec::new()), None);
    }
    let store = Store::open(&folder.0, most).unwrap();
    assert!(there(&store, 1, 1000) && there(&store, 2, 70_000) && there(&store, 3, 0));
    assert_eq!(store.get(&key(1), "g:\\other", &mut [0; 1000], &mut Vec::new()), None);
    // No more than it may have.
    store.write(&[new(5, 900_000), new(6, 100_000)]).unwrap();
    assert!(there(&store, 5, 900_000) && !there(&store, 6, 100_000));
}

#[test]
fn a_lower_limit_preserves_existing_textures_and_stops_growth() {
    let folder = Folder::new("lower-limit");
    let files = || ["data.bin", "index.bin"].map(|name| std::fs::read(folder.0.join(name)).unwrap());
    Store::open(&folder.0, 8192).unwrap().write(&[new(1, 2048)]).unwrap();
    let saved = files();
    {
        let store = Store::open(&folder.0, 1024).unwrap();
        assert!(there(&store, 1, 2048));
        store.write(&[new(2, 64)]).unwrap();
        assert!(!there(&store, 2, 64));
    }
    assert_eq!(files(), saved);
    let store = Store::open(&folder.0, 8192).unwrap();
    store.write(&[new(2, 64)]).unwrap();
    assert!(there(&store, 1, 2048) && there(&store, 2, 64));
}

#[test]
fn the_queued_record_is_the_data_on_disk_and_only_the_payload_is_counted() {
    let folder = Folder::new("queued-record");
    let store = Store::open(&folder.0, 8192).unwrap();
    let name = "g:\\é.x";
    let mut payload = [1, 2, 3, 4];
    let place = Place { at: START as u64, name: 7, bytes: 4, sum: crc32(0, &payload) };
    let expected = [b"LDSR\x07\x00\x00\x00".as_slice(), &key(1).0, name.as_bytes(), &payload].concat();
    lock(&store.queue).bytes = WAITING - payload.len();
    store.keep(key(1), name, &payload);
    payload.fill(0);
    store.keep(key(2), name, &payload);
    let mut queue = lock(&store.queue);
    assert_eq!(queue.bytes, WAITING);
    assert_eq!(queue.new.len(), 1);
    let item = queue.new.pop_front().unwrap();
    drop(queue);
    assert_eq!(item.record, expected);
    assert_eq!(item.bytes(), &[1, 2, 3, 4]);
    store.write(&[item, new(1, 16)]).unwrap();
    store.write(&[new(1, 32)]).unwrap();
    assert_eq!(std::fs::read(folder.0.join("data.bin")).unwrap()[START..], expected);
    assert_eq!(std::fs::read(folder.0.join("index.bin")).unwrap()[START..], place.entry(&key(1)));
    assert_eq!(store.new.load(Relaxed), 1);
}

#[test]
fn full_cache_avoids_queue_copies_and_still_accepts_an_exact_fit() {
    let folder = Folder::new("cache-queue");
    let first = new(1, 128);
    let limit = (START + first.record.len() + HEAD + "g:\\2.x".len() + 64) as u64;
    let keep = |store: &Store, i, n| store.keep(key(i), &format!("g:\\{i}.x"), &bytes(n, i));
    let store = Store::open(&folder.0, limit).unwrap();
    store.write(&[first]).unwrap();
    keep(&store, 3, 65);
    keep(&store, 10, 64);
    assert_eq!(lock(&store.queue).bytes, 0);
    keep(&store, 2, 64);
    assert_eq!(lock(&store.queue).bytes, 64);
    // The writer must recheck space when two records would fit separately.
    keep(&store, 5, 64);
    let batch: Vec<_> = lock(&store.queue).new.drain(..).collect();
    assert_eq!(batch.len(), 2);
    store.write(&batch).unwrap();
    assert!(there(&store, 2, 64));
    assert_eq!(lock(&store.files).ends[0], limit);
    assert_eq!(store.known.read().unwrap().len(), 2);
    drop(store);
    for cap in [limit, limit - 1] {
        let store = Store::open(&folder.0, cap).unwrap();
        keep(&store, 5, 64);
        assert!(lock(&store.queue).new.is_empty());
        assert!(there(&store, 1, 128) && there(&store, 2, 64));
    }
}

/// However the last run ended, what was whole is there, and what comes next is whole.
#[test]
fn a_torn_end_is_cut_off() {
    let folder = Folder::new("torn");
    let sizes = |folder: &Folder| ["data.bin", "index.bin"].map(|name| std::fs::metadata(folder.0.join(name)).unwrap().len());
    Store::open(&folder.0, 1 << 30).unwrap().write(&[new(1, 1000), new(2, 2000)]).unwrap();
    let whole = sizes(&folder);
    // Bytes of a third texture without its entry, and half an entry.
    for (name, more) in [("data.bin", 777), ("index.bin", 30)] {
        use std::io::Write;
        OpenOptions::new().append(true).open(folder.0.join(name)).unwrap().write_all(&vec![9; more]).unwrap();
    }
    let store = Store::open(&folder.0, 1 << 30).unwrap();
    assert!(sizes(&folder) == whole && there(&store, 1, 1000) && there(&store, 2, 2000));
    store.write(&[new(3, 3000)]).unwrap();
    drop(store);
    // An entry whose texture never arrived.
    let data = OpenOptions::new().write(true).open(folder.0.join("data.bin")).unwrap();
    data.set_len(sizes(&folder)[0] - 1).unwrap();
    drop(data);
    let store = Store::open(&folder.0, 1 << 30).unwrap();
    assert!(there(&store, 1, 1000) && there(&store, 2, 2000) && !there(&store, 3, 3000));
    store.write(&[new(3, 3000), new(4, 4000)]).unwrap();
    drop(store);
    let store = Store::open(&folder.0, 1 << 30).unwrap();
    assert!((1..=4).all(|i| there(&store, i, i as usize * 1000)));
}

/// A texture that is not what it was is not given out, and the next one in its place is.
#[test]
fn wrong_bytes_are_found() {
    let folder = Folder::new("wrong");
    let store = Store::open(&folder.0, 1 << 30).unwrap();
    store.write(&[new(1, 1000), new(2, 2000)]).unwrap();
    let place = store.known.read().unwrap()[&key(1)];
    write_at(&lock(&store.files).data, &[!bytes(1000, 1)[500]], place.at + place.all() as u64 - 500).unwrap();
    assert!(!there(&store, 1, 1000) && there(&store, 2, 2000) && !store.known.read().unwrap().contains_key(&key(1)));
    store.write(&[new(1, 1000)]).unwrap();
    assert!(there(&store, 1, 1000));
    drop(store);
    let store = Store::open(&folder.0, 1 << 30).unwrap();
    assert!(there(&store, 1, 1000) && there(&store, 2, 2000));
}

/// Other unpacking code: nothing of the old one's is used.
#[test]
fn another_beginning_starts_anew() {
    let folder = Folder::new("anew");
    Store::open(&folder.0, 1 << 30).unwrap().write(&[new(1, 1000)]).unwrap();
    let index = OpenOptions::new().write(true).open(folder.0.join("index.bin")).unwrap();
    write_at(&index, &[1], 20).unwrap();
    drop(index);
    let store = Store::open(&folder.0, 1 << 30).unwrap();
    assert!(!there(&store, 1, 1000));
    assert_eq!(lock(&store.files).ends, [START as u64; 2]);
    store.write(&[new(1, 1000)]).unwrap();
    assert!(there(&store, 1, 1000));
}

/// What the thread that writes is given it writes, and the count of what waits goes down again.
#[test]
fn what_is_handed_over_is_written() {
    let folder = Folder::new("handed");
    let store: &'static Store = Box::leak(Box::new(Store::open(&folder.0, 1 << 30).unwrap()));
    std::thread::spawn(|| store.work());
    for i in 1..50 {
        store.keep(key(i), &format!("g:\\{i}.x"), &bytes(i as usize * 100, i));
    }
    store.keep(key(99), "g:\\99.x", &vec![0; WAITING]);
    let began = std::time::Instant::now();
    while lock(&store.queue).bytes != 0 || store.new.load(Relaxed) < 49 {
        assert!(began.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!((1..50).all(|i| there(store, i, i as usize * 100)));
}

/// Textures the versions before this one unpacked are found by the same key, and unpacking them here gives the same bytes. Nothing is written.
#[test]
#[ignore = "needs the game's folder (HUSTLER_TEST_GAME) and one with textures kept earlier (HUSTLER_TEST_UNPACKED)"]
fn earlier_versions_kept_the_same() {
    let from = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap());
    let (game, kept) = (from("HUSTLER_TEST_GAME"), from("HUSTLER_TEST_UNPACKED"));
    let index = std::fs::read(kept.join("index.bin")).unwrap();
    let data = std::fs::File::open(kept.join("data.bin")).unwrap();
    assert_eq!(index[..START], start());
    let entries: Vec<_> = index[START..].chunks_exact(ENTRY).filter_map(Place::of).collect();
    let tables = bcpack::Tables::builtin().unwrap();
    let mut files: HashMap<String, File> = HashMap::new();
    let mut formats = [0; 8];
    for (key, place) in entries.iter().step_by((entries.len() / 1500).max(1)) {
        let mut all = vec![0; place.all()];
        data.seek_read(&mut all, place.at).unwrap();
        let name = String::from_utf8(all[HEAD..HEAD + place.name as usize].to_vec()).unwrap();
        assert!(all.starts_with(&record(key, &name, &[])));
        let file = files.entry(name.clone()).or_insert_with(|| {
            let path = game.join(name.strip_prefix("g:\\").unwrap());
            File::open(&path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>(), &name).unwrap()
        });
        let word = |at: usize| u32::from_le_bytes(key.0[at..at + 4].try_into().unwrap());
        let (at, stored, bytes, format) = (u64::from_le_bytes(key.0[24..32].try_into().unwrap()), word(32), word(40), (word(44) >> 1) as u8);
        assert_eq!(*key, Key::new(file, at, stored, bytes, format), "{name} at {at:#x}");
        let (mut packed, mut out) = (vec![0; stored as usize], vec![0; bytes as usize]);
        file.read(at, &mut packed).unwrap();
        bcpack::decode(format, &packed, &mut out, &tables).unwrap();
        assert!(out[..place.bytes as usize] == all[place.all() - place.bytes as usize..], "{name} at {at:#x}, format {format}");
        formats[format as usize] += 1;
    }
    println!("{} entries of {} files, looked at by format: {formats:?}", entries.len(), files.len());
}
