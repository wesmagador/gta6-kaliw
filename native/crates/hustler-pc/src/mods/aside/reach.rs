// Kaliw, 2026-12-31: GPL-3.0-or-later.
//! How a mod gets into the game, found without knowing the mod: what the memory of a program or library has otherwise than its file, and where that
//! leads. A mod is only ever run because something of the game's or of Windows' was changed to go there. Nothing here writes, or needs Windows.
use std::collections::HashMap;
use std::ops::Range;

use iced_x86::{Code, Decoder, DecoderOptions, FlowControl, Instruction, OpKind};
use larp_pe::layout::{data_directory_offset, read_u32};
use larp_pe::{ImageInfo, ImportSymbol};

const EXECUTE: u32 = 0x2000_0000;
const WRITE: u32 = 0x8000_0000;
const RELOCATIONS: usize = 5;
/// A jump that reaches 2 GiB, and `jmp [rip+0]` with the address behind it.
pub(super) const NEAR: usize = 5;
pub(super) const FAR: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];

/// What lies at an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// A mod's library: which.
    Mod(usize),
    /// The plugin host or the online client: they stay.
    Stays,
    /// Another library, or the game.
    Library,
    /// Code that belongs to no library, as the jumps that lead to a mod do.
    Loose,
    Nothing,
}

/// The memory of the process.
pub(super) trait Memory {
    /// Fills `into` as far as there is anything at `at`: so many bytes.
    fn read(&self, at: usize, into: &mut [u8]) -> usize;
    fn place(&self, at: usize) -> Place;

    fn word(&self, at: usize) -> Option<usize> {
        let mut word = [0; 8];
        (self.read(at, &mut word) == 8).then(|| usize::from_le_bytes(word))
    }
}

/// A part of a program as its file has it.
#[derive(Debug)]
pub(super) struct Part {
    pub rva: usize,
    pub bytes: Vec<u8>,
    pub code: bool,
    pub written: bool,
}

/// A program or library as Windows laid it out from its file, before anybody changed anything.
#[derive(Debug)]
pub(super) struct Image {
    pub base: usize,
    pub size: usize,
    pub parts: Vec<Part>,
    /// What stands where Windows writes the addresses of what it asks other libraries for.
    pub imports: HashMap<usize, (String, ImportSymbol)>,
}

impl Image {
    pub fn laid_out(file: &[u8], base: usize) -> Option<Image> {
        let info = ImageInfo::parse(file).ok()?;
        let mut parts: Vec<Part> = info.sections.iter().map(|s| {
            let len = (if s.virtual_size == 0 { s.file_size } else { s.virtual_size }) as usize;
            let from = s.file_offset as usize;
            let mut bytes = file.get(from..(from + len.min(s.file_size as usize)).min(file.len())).unwrap_or_default().to_vec();
            bytes.resize(len, 0);
            Part { rva: s.rva as usize, bytes, code: s.characteristics & EXECUTE != 0, written: s.characteristics & WRITE != 0 }
        }).collect();
        if let Some(at) = data_directory_offset(file, RELOCATIONS) {
            let (rva, len) = (read_u32(file, at)? as usize, read_u32(file, at + 4)? as usize);
            relocate(&mut parts, rva, len, (base as u64).wrapping_sub(info.image_base));
        }
        let imports = info.imports.iter().chain(&info.delay_imports)
            .flat_map(|m| m.entries.iter().map(|e| (e.iat_slot_rva as usize, (m.dll.clone(), e.symbol.clone())))).collect();
        Some(Image { base, size: info.size_of_image as usize, parts, imports })
    }

    fn holds(&self, at: usize) -> bool {
        at.wrapping_sub(self.base) < self.size
    }

    /// The bytes at `at`, all in one part.
    pub fn original(&self, at: usize, len: usize) -> Option<&[u8]> {
        let rva = at.checked_sub(self.base)?;
        self.parts.iter().find_map(|p| p.bytes.get(rva.checked_sub(p.rva)?..rva.checked_sub(p.rva)? + len))
    }
}

/// Every address in the image that is one of Windows' to correct for where the image lies.
fn relocate(parts: &mut [Part], rva: usize, len: usize, by: u64) {
    let Some(table) = parts.iter().find_map(|p| p.bytes.get(rva.checked_sub(p.rva)?..rva.checked_sub(p.rva)?.checked_add(len)?)).map(<[u8]>::to_vec) else { return };
    if by == 0 {
        return;
    }
    let mut at = 0;
    while let (Some(page), Some(size)) = (read_u32(&table, at), read_u32(&table, at + 4)) {
        if size < 8 {
            break;
        }
        for entry in table.get(at + 8..at + size as usize).unwrap_or_default().chunks_exact(2) {
            let entry = u16::from_le_bytes([entry[0], entry[1]]);
            let to = page as usize + usize::from(entry & 0xFFF);
            // (10: a word of 64 bits, the only kind there is in such a program.)
            if entry >> 12 == 10
                && let Some(word) = parts.iter_mut().find_map(|p| p.bytes.get_mut(to.checked_sub(p.rva)?..to.checked_sub(p.rva)? + 8))
            {
                let value = u64::from_le_bytes(word.try_into().expect("eight bytes")).wrapping_add(by);
                word.copy_from_slice(&value.to_le_bytes());
            }
        }
        at += size as usize;
    }
}

/// Where `now` is not `was`. Two places so close belong to one change, some of whose bytes happen to be what they were.
pub(super) fn differences(was: &[u8], now: &[u8]) -> Vec<Range<usize>> {
    const BLOCK: usize = 4096;
    const CLOSE: usize = 4;
    let mut found: Vec<Range<usize>> = Vec::new();
    for (block, (a, b)) in was.chunks(BLOCK).zip(now.chunks(BLOCK)).enumerate() {
        if a == b {
            continue;
        }
        for i in (0..a.len().min(b.len())).filter(|&i| a[i] != b[i]) {
            let at = block * BLOCK + i;
            match found.last_mut() {
                Some(last) if at - last.end <= CLOSE => last.end = at + 1,
                _ => found.push(at..at + 1),
            }
        }
    }
    found
}

/// Where the instruction may have the processor go next, besides the one behind it.
fn goes_to(memory: &dyn Memory, i: &Instruction) -> Option<usize> {
    let jumps = matches!(i.flow_control(), FlowControl::UnconditionalBranch | FlowControl::Call | FlowControl::ConditionalBranch | FlowControl::IndirectBranch | FlowControl::IndirectCall);
    if jumps && matches!(i.op0_kind(), OpKind::NearBranch64) {
        return Some(i.near_branch64() as usize);
    }
    if jumps && i.is_ip_rel_memory_operand() {
        return memory.word(i.ip_rel_memory_address() as usize);
    }
    // (An address for a jump or a call through a register.)
    (i.code() == Code::Mov_r64_imm64).then(|| i.immediate64() as usize)
}

fn at(memory: &dyn Memory, at: usize) -> Option<Instruction> {
    let mut bytes = [0; 15];
    let read = memory.read(at, &mut bytes);
    let i = Decoder::with_ip(64, &bytes[..read], at as u64, DecoderOptions::NONE).decode();
    (!i.is_invalid()).then_some(i)
}

/// The mod that code at `from` leads to, through loose code only: a mod's jump may go by several.
pub(super) fn leads(memory: &dyn Memory, from: usize) -> Option<usize> {
    let (mut next, mut seen) = (vec![from], Vec::new());
    while let Some(place) = next.pop() {
        match memory.place(place) {
            Place::Mod(which) => return Some(which),
            Place::Loose if seen.len() < 32 && !seen.contains(&place) => {
                seen.push(place);
                next.extend(straight(memory, place).0.iter().filter_map(|i| goes_to(memory, i)));
            }
            _ => {}
        }
    }
    None
}

/// The instructions from `from` on until the processor surely goes elsewhere, and where to if that is known.
fn straight(memory: &dyn Memory, from: usize) -> (Vec<Instruction>, Option<usize>) {
    let mut bytes = [0; 512];
    let read = memory.read(from, &mut bytes);
    let mut decoder = Decoder::with_ip(64, &bytes[..read], from as u64, DecoderOptions::NONE);
    let mut all = Vec::new();
    while decoder.can_decode() && all.len() < 96 {
        let i = decoder.decode();
        if i.is_invalid() {
            break;
        }
        all.push(i);
        if matches!(i.flow_control(), FlowControl::UnconditionalBranch | FlowControl::IndirectBranch | FlowControl::Return | FlowControl::Interrupt) {
            return (all, goes_to(memory, &i));
        }
    }
    (all, None)
}

/// A detour of what stays, by the library that makes them all (MinHook): `relay` jumps into it, and `original` is the function as it found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kept {
    pub relay: usize,
    pub original: usize,
    /// Where `original` goes on.
    behind: Option<usize>,
}

/// MinHook has a slot of so many bytes for each: the function's first instructions, the jump behind them, and then the relay.
const SLOT: usize = 64;

pub(super) fn kept(memory: &dyn Memory, loose: &[Range<usize>]) -> Vec<Kept> {
    let mut found = Vec::new();
    for region in loose {
        let mut bytes = vec![0; region.len()];
        let read = memory.read(region.start, &mut bytes);
        for i in memchr::memmem::find_iter(&bytes[..read], &FAR) {
            let relay = region.start + i;
            if memory.word(relay + FAR.len()).is_some_and(|to| memory.place(to) == Place::Stays) {
                let original = relay & !(SLOT - 1);
                if original < relay {
                    found.push(Kept { relay, original, behind: straight(memory, original).1 });
                }
            }
        }
    }
    found
}

/// Bytes to be written, and what stands there until then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Edit {
    pub at: usize,
    pub now: Vec<u8>,
    pub then: Vec<u8>,
    pub code: bool,
}

/// What is to be done for a program or library.
#[derive(Debug, Default)]
pub(super) struct Plan {
    pub edits: Vec<Edit>,
    /// Mods that something leads to which cannot be put back.
    pub stuck: Vec<usize>,
    /// Addresses of a mod's in data, whose use nobody knows.
    pub noted: usize,
    /// Changed code that leads to no mod: the program's own changes, or a mod's that only alters the game's bytes.
    pub other: Vec<Range<usize>>,
}

/// What `original` calls for: the address of what an import names.
pub(super) type Finds<'a> = &'a dyn Fn(&str, &ImportSymbol) -> Option<usize>;
/// Puts code near an address where it can be run.
pub(super) type Puts<'a> = &'a mut dyn FnMut(usize, &dyn Fn(usize) -> Option<Vec<u8>>) -> Option<usize>;

/// How `image` gets back to what it was where it leads to a mod.
pub(super) fn plan(memory: &dyn Memory, image: &Image, kept: &[Kept], finds: Finds, puts: Puts) -> Plan {
    let mut plan = Plan::default();
    for part in &image.parts {
        let mut now = vec![0; part.bytes.len()];
        let from = image.base + part.rva;
        // (A part Windows has let go of after the start is none any more.)
        if memory.read(from, &mut now) != now.len() {
            continue;
        }
        if part.code {
            code(memory, image, part, &now, kept, &mut plan, puts);
        } else {
            data(memory, image, part, &now, finds, &mut plan);
        }
    }
    plan
}

fn code(memory: &dyn Memory, image: &Image, part: &Part, now: &[u8], kept: &[Kept], plan: &mut Plan, puts: Puts) {
    let from = image.base + part.rva;
    let changed = differences(&part.bytes, now);
    // The change may begin in the middle of its first instruction, whose first bytes were the same before.
    let enters = |run: &Range<usize>| {
        (run.start.saturating_sub(2)..run.end).filter_map(|i| Some((i, goes_to(memory, &at(memory, from + i)?)?))).collect::<Vec<_>>()
    };
    let all: Vec<_> = changed.into_iter().map(|run| { let to = enters(&run); (run, to) }).collect();
    let mut a_mods = vec![None; all.len()];
    for (which, (_, to)) in all.iter().enumerate() {
        a_mods[which] = to.iter().find_map(|&(i, to)| Some((i, leads(memory, to)?)));
    }
    // (A function that begins with a short jump to a longer one just before it.)
    for which in 0..all.len() {
        if a_mods[which].is_none() {
            a_mods[which] = all[which].1.iter().find_map(|&(i, to)| {
                let to = to.checked_sub(from)?;
                let over = (0..all.len()).find(|&o| o != which && all[o].0.start.saturating_sub(2) <= to && to < all[o].0.end)?;
                Some((i, a_mods[over]?.1))
            });
        }
    }
    for ((run, to), a_mod) in all.into_iter().zip(a_mods) {
        if let Some((enters, _)) = a_mod {
            let end = run.end.max(enters + NEAR).min(now.len());
            let mut run = run.start.min(enters)..run.end;
            let mut then = part.bytes[run.clone()].to_vec();
            // What stays had this function before the mod, which stands in front of it.
            let site = from + enters;
            if let Some(keeps) = kept.iter().find(|k| k.behind.is_some_and(|b| b > site && b - site <= 20)) {
                if let Ok(by) = i32::try_from(keeps.relay as i64 - (site + NEAR) as i64) {
                    run.end = end.max(run.end);
                    then = now[run.clone()].to_vec();
                    let own = run.end.min(run.start + part.bytes.len());
                    then.copy_from_slice(&part.bytes[run.start..own]);
                    then[..NEAR].copy_from_slice(&[&[0xE9][..], &by.to_le_bytes()].concat());
                }
            }
            plan.edits.push(Edit { at: from + run.start, now: now[run].to_vec(), then, code: true });
            continue;
        }
        // The mod had the function before what stays, which goes on to it.
        let behind = to.iter().find_map(|&(i, to)| {
            let keeps = kept.iter().find(|k| k.relay == to)?;
            Some((from + i, keeps.original, leads(memory, keeps.original)?))
        });
        let Some((site, original, which)) = behind else {
            plan.other.push(from + run.start..from + run.end);
            continue;
        };
        let len = run.end + part.rva + image.base - site;
        let mut first = [0; FAR.len() + 8];
        let stub = (memory.read(original, &mut first) == first.len() && first.starts_with(&FAR))
            .then(|| puts(site, &|to| moved(image, site, len.max(NEAR), to))).flatten();
        match stub {
            Some(stub) => plan.edits.push(Edit { at: original + FAR.len(), now: first[FAR.len()..].to_vec(), then: stub.to_le_bytes().to_vec(), code: true }),
            None => plan.stuck.push(which),
        }
    }
}

/// The function's first instructions as its file has them, at least `len` bytes of them, for `to`, and the way back behind them.
fn moved(image: &Image, site: usize, len: usize, to: usize) -> Option<Vec<u8>> {
    let bytes = (1..=len + 15).rev().find_map(|n| image.original(site, n))?;
    let mut decoder = Decoder::with_ip(64, bytes, site as u64, DecoderOptions::NONE);
    let mut out = Vec::new();
    while out.len() < len {
        let i = decoder.decode();
        if i.is_invalid() {
            return None;
        }
        let start = out.len();
        out.extend_from_slice(&bytes[start..start + i.len()]);
        let branch = i.op_count() > 0 && i.op0_kind() == OpKind::NearBranch64;
        let (field, aimed) = if branch {
            // (A short one does not reach that far.)
            if i.len() < NEAR { return None }
            (i.len() - 4, i.near_branch64())
        } else if i.is_ip_rel_memory_operand() {
            (decoder.get_constant_offsets(&i).displacement_offset(), i.ip_rel_memory_address())
        } else {
            continue;
        };
        let by = i32::try_from(aimed.wrapping_sub((to + start + i.len()) as u64) as i64).ok()?;
        out[start + field..start + field + 4].copy_from_slice(&by.to_le_bytes());
    }
    let back = site + out.len();
    out.extend_from_slice(&FAR);
    out.extend_from_slice(&back.to_le_bytes());
    Some(out)
}

/// How many of a function's first bytes a jump takes the place of, and where in them something is counted from the instruction's own place. Nothing:
/// they cannot run elsewhere.
pub(super) fn first_instructions(code: &[u8], at: usize) -> Option<(usize, Vec<usize>)> {
    let mut decoder = Decoder::with_ip(64, code, at as u64, DecoderOptions::NONE);
    let (mut len, mut fields) = (0, Vec::new());
    while len < NEAR {
        let i = decoder.decode();
        if i.is_invalid() || i.flow_control() != FlowControl::Next {
            return None;
        }
        if i.is_ip_rel_memory_operand() {
            let from = decoder.get_constant_offsets(&i).displacement_offset();
            // (What is behind the field would be counted too.)
            if from + 4 != i.len() { return None }
            fields.push(len + from);
        }
        len += i.len();
    }
    Some((len, fields))
}

fn data(memory: &dyn Memory, image: &Image, part: &Part, now: &[u8], finds: Finds, plan: &mut Plan) {
    const WORD: usize = 8;
    let whole = |bytes: &[u8]| usize::from_le_bytes(bytes.try_into().expect("eight bytes"));
    let blocks = part.bytes.chunks(4096).zip(now.chunks(4096)).enumerate().filter(|(_, (was, is))| was != is);
    for (block, (was, is)) in blocks {
        for (i, (was, is)) in was.chunks_exact(WORD).zip(is.chunks_exact(WORD)).enumerate().filter(|(_, (was, is))| was != is) {
            let rva = part.rva + block * 4096 + i * WORD;
            let to = whole(is);
            let which = match memory.place(to) {
                Place::Mod(which) => which,
                // (In written data any number may look like an address: only what surely is one counts.)
                Place::Loose if !part.written || image.imports.contains_key(&rva) => match leads(memory, to) { Some(which) => which, None => continue },
                _ => continue,
            };
            let then = match image.imports.get(&rva) {
                Some((library, what)) => finds(library, what),
                None => Some(whole(was)).filter(|&was| was != 0 && image.holds(was)),
            };
            match then {
                Some(then) => plan.edits.push(Edit { at: image.base + rva, now: is.to_vec(), then: then.to_le_bytes().to_vec(), code: false }),
                None if part.written => plan.noted += 1,
                None => plan.stuck.push(which),
            }
        }
    }
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
