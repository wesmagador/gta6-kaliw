// Kaliw, 2026-12-28: GPL-3.0-or-later.
//! The PC program's icon ([`super::program::make`]). The game's exe has none, as a console shows none, so Windows would show the player an empty
//! page for it. What else the exe has among its resources stays: a resource says where its own table stands, not where the program ends, so the
//! table is written anew behind the program, and the bytes it names stay where they are.
use larp_pe::ImageInfo;

const ICON: u32 = 3;
const GROUP: u32 = 14;
/// How the program's own icon is asked for. (The first group of a program is the one Windows shows.)
const FIRST: u32 = 1;

#[derive(Clone, Debug, PartialEq, PartialOrd, Eq, Ord)]
enum Id {
    // (Names stand before numbers.)
    Name(Vec<u16>),
    Number(u32),
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Folder(Vec<(Id, Node)>),
    /// Bytes of the original's: where, how many, and their code page.
    There([u32; 3]),
    New(Vec<u8>),
}

const NAMED: u32 = 1 << 31;

fn half(of: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(of.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn word(of: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(of.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// The folder at `at` of a table of resources. (Three deep: what, which, in which language.)
fn read(table: &[u8], at: usize, deep: usize) -> Option<Node> {
    let count = usize::from(half(table, at + 12)?) + usize::from(half(table, at + 14)?);
    let one = |i: usize| {
        let (id, to) = (word(table, at + 16 + 8 * i)?, word(table, at + 20 + 8 * i)?);
        let id = if id & NAMED == 0 {
            Id::Number(id)
        } else {
            let name = (id & !NAMED) as usize;
            Id::Name((0..usize::from(half(table, name)?)).map(|c| half(table, name + 2 + 2 * c)).collect::<Option<_>>()?)
        };
        let node = if to & NAMED == 0 {
            Node::There([word(table, to as usize)?, word(table, to as usize + 4)?, word(table, to as usize + 8)?])
        } else {
            read(table, (to & !NAMED) as usize, deep.checked_sub(1)?)?
        };
        Some((id, node))
    };
    (0..count).map(one).collect::<Option<_>>().map(Node::Folder)
}

/// The two kinds of resources an `.ico` file becomes: its pictures, and the group that names them.
fn of_file(ico: &[u8]) -> Option<[(Id, Node); 2]> {
    let one = |id: u32, bytes: Vec<u8>| (Id::Number(id), Node::Folder(vec![(Id::Number(0), Node::New(bytes))]));
    let count = half(ico, 4)?;
    let mut group = ico.get(..6)?.to_vec();
    let mut pictures = Vec::new();
    for i in 0..count {
        let row = 6 + 16 * usize::from(i);
        let (bytes, from) = (word(ico, row + 8)? as usize, word(ico, row + 12)? as usize);
        group.extend_from_slice(ico.get(row..row + 12)?);
        group.extend_from_slice(&(i + 1).to_le_bytes());
        pictures.push(one(u32::from(i) + 1, ico.get(from..from.checked_add(bytes)?)?.to_vec()));
    }
    let fits = half(ico, 0)? == 0 && half(ico, 2)? == 1 && count > 0;
    fits.then(|| [(Id::Number(ICON), Node::Folder(pictures)), (Id::Number(GROUP), Node::Folder(vec![one(FIRST, group)]))])
}

/// A table as it stands at `rva`: the folders, then where the bytes are, then names, then bytes that are new.
fn write(root: &Node, rva: u32) -> Vec<u8> {
    fn sizes(node: &Node) -> [usize; 3] {
        let Node::Folder(of) = node else { return [0, 16, 0] };
        of.iter().fold([16 + 8 * of.len(), 0, 0], |[a, b, c], (id, node)| {
            let [x, y, z] = sizes(node);
            [a + x, b + y, c + z + if let Id::Name(name) = id { 2 + 2 * name.len() } else { 0 }]
        })
    }
    struct Out {
        bytes: Vec<u8>,
        /// Where the next one of each goes.
        next: [usize; 3],
        rva: u32,
    }
    impl Out {
        fn set(&mut self, at: usize, bytes: &[u8]) {
            self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
        }

        /// Writes a node and says where it is.
        fn node(&mut self, node: &Node) -> u32 {
            let of = match node {
                Node::Folder(of) => of,
                Node::There(is) => return self.leaf(*is),
                Node::New(new) => {
                    self.bytes.resize(self.bytes.len().next_multiple_of(8), 0);
                    let at = self.rva + self.bytes.len() as u32;
                    self.bytes.extend_from_slice(new);
                    return self.leaf([at, new.len() as u32, 0]);
                }
            };
            let at = self.next[0];
            self.next[0] += 16 + 8 * of.len();
            let named = of.iter().filter(|(id, _)| matches!(id, Id::Name(_))).count();
            self.set(at + 12, &(named as u16).to_le_bytes());
            self.set(at + 14, &((of.len() - named) as u16).to_le_bytes());
            for (i, (id, node)) in of.iter().enumerate() {
                let id = match id {
                    Id::Number(n) => *n,
                    Id::Name(name) => {
                        let at = self.next[2];
                        self.next[2] += 2 + 2 * name.len();
                        self.set(at, &(name.len() as u16).to_le_bytes());
                        self.set(at + 2, &name.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>());
                        at as u32 | NAMED
                    }
                };
                let to = self.node(node);
                self.set(at + 16 + 8 * i, &id.to_le_bytes());
                self.set(at + 20 + 8 * i, &to.to_le_bytes());
            }
            at as u32 | NAMED
        }

        fn leaf(&mut self, is: [u32; 3]) -> u32 {
            let at = self.next[1];
            self.next[1] += 16;
            self.set(at, &is.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>());
            at as u32
        }
    }
    let [folders, leaves, names] = sizes(root);
    let mut out = Out { bytes: vec![0; folders + leaves + names], next: [0, folders, folders + leaves], rva };
    out.node(root);
    out.bytes
}

/// The table of resources of `original` with an icon, to stand at `rva`. Nothing: it has one of its own, or what it has cannot be read, and stays.
/// `old`: where its own table is and how long, by its headers.
pub(super) fn resources(original: &[u8], info: &ImageInfo, old: [u32; 2], ico: &[u8], rva: u32) -> Option<Vec<u8>> {
    let mut root = if old == [0, 0] {
        Vec::new()
    } else {
        let section = info.sections.iter().find(|s| s.rva <= old[0] && old[0] - s.rva < s.file_size)?;
        let (from, end) = (section.file_offset + (old[0] - section.rva), section.file_offset + section.file_size);
        let Node::Folder(has) = read(original.get(from as usize..end as usize)?, 0, 4)? else { return None };
        has
    };
    if root.iter().any(|(id, _)| [Id::Number(ICON), Id::Number(GROUP)].contains(id)) {
        return None;
    }
    root.extend(of_file(ico)?);
    // (Windows looks for them by halves.)
    root.sort_by(|a, b| a.0.cmp(&b.0));
    Some(write(&Node::Folder(root), rva))
}

/// Kaliw's, of the program this process was started as; nothing: it has none.
///
/// It is read once, and has to be before [`super::program::as_the_original`]: Windows finds no resources behind the size the headers say.
pub(crate) fn own(small: bool) -> isize {
    static READ: [std::sync::OnceLock<isize>; 2] = [const { std::sync::OnceLock::new() }; 2];
    *READ[usize::from(small)].get_or_init(|| read_own(small))
}

fn read_own(small: bool) -> isize {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON};
    let [w, h] = if small { [SM_CXSMICON, SM_CYSMICON] } else { [SM_CXICON, SM_CYICON] };
    // SAFETY: plain questions; a number stands for the name, and a shared icon is nobody's to destroy.
    unsafe {
        LoadImageW(GetModuleHandleW(std::ptr::null()), std::ptr::without_provenance(FIRST as usize), IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(h), LR_SHARED) as isize
    }
}

#[cfg(test)]
pub(super) const KALIWS: &[u8] = include_bytes!("../../../../../assets/gtakaliw.ico");

/// Whether a table names a group of icons.
#[cfg(test)]
pub(super) fn has_one(table: &[u8]) -> bool {
    matches!(read(table, 0, 4), Some(Node::Folder(kinds)) if kinds.iter().any(|(id, _)| *id == Id::Number(GROUP)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_reads_back_as_it_was_written() {
        let leaf = |n: u32| Node::There([0x1000 * n, n, 1252]);
        let deep = |id: Id, n: u32| (id, Node::Folder(vec![(Id::Number(1033), leaf(n))]));
        let name = |text: &str| Id::Name(text.encode_utf16().collect());
        let root = Node::Folder(vec![
            (name("DATA"), Node::Folder(vec![deep(name("ONE"), 1), deep(Id::Number(5), 2)])),
            (Id::Number(16), Node::Folder(vec![deep(Id::Number(1), 3)])),
        ]);
        assert_eq!(read(&write(&root, 0x5000), 0, 4), Some(root));
    }

    #[test]
    fn the_icon_goes_beside_what_is_there() {
        let [pictures, group] = of_file(KALIWS).unwrap();
        let table = write(&Node::Folder(vec![pictures, group]), 0x7000);
        let Some(Node::Folder(kinds)) = read(&table, 0, 4) else { panic!("it does not read back") };
        assert_eq!(kinds.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), [Id::Number(ICON), Id::Number(GROUP)]);
        let Node::Folder(pictures) = &kinds[0].1 else { panic!("no pictures") };
        assert_eq!(pictures.len(), usize::from(half(KALIWS, 4).unwrap()));
        let Node::Folder(languages) = &pictures[0].1 else { panic!("no language") };
        let Node::There([at, len, _]) = languages[0].1 else { panic!("no bytes") };
        let from = word(KALIWS, 6 + 12).unwrap() as usize;
        assert_eq!(table[(at - 0x7000) as usize..][..len as usize], KALIWS[from..][..len as usize]);
        assert!(of_file(b"no icon").is_none());
        assert!(of_file(&KALIWS[..200]).is_none(), "cut short");
    }
}
