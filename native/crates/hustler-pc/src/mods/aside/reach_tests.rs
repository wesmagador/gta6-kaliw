use super::*;

/// The game's code at `GAME`, a mod at `MOD`, what stays at `HOST`, and loose code at `LOOSE`.
const GAME: usize = 0x1_4000_0000;
const LOOSE: usize = 0x1_3000_0000;
const MOD: usize = 0x7FFA_1000_0000;
const HOST: usize = 0x7FFB_2000_0000;

struct Fake {
    game: Vec<u8>,
    loose: Vec<u8>,
}

impl Memory for Fake {
    fn read(&self, at: usize, into: &mut [u8]) -> usize {
        let from = [(GAME, &self.game), (LOOSE, &self.loose)].into_iter().find_map(|(base, bytes)| bytes.get(at.checked_sub(base)?..));
        let n = from.map_or(0, |bytes| bytes.len().min(into.len()));
        into[..n].copy_from_slice(&from.unwrap_or_default()[..n]);
        n
    }

    fn place(&self, at: usize) -> Place {
        match at {
            MOD..0x7FFA_1001_0000 => Place::Mod(0),
            HOST..0x7FFB_2001_0000 => Place::Stays,
            GAME..0x1_4001_0000 => Place::Library,
            LOOSE..0x1_3001_0000 => Place::Loose,
            _ => Place::Nothing,
        }
    }
}

/// `push rbx; sub rsp, 20h; mov rbx, rcx; mov rax, [rip+100h]; ret`.
const FUNCTION: [u8; 17] = [0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCB, 0x48, 0x8B, 0x05, 0, 1, 0, 0, 0x90, 0xC3];
const AT: usize = 0x100;

fn fake() -> (Fake, Image) {
    let mut game = vec![0xCC; 0x1000];
    game[AT..AT + FUNCTION.len()].copy_from_slice(&FUNCTION);
    let image = Image { base: GAME, size: 0x1_0000, parts: vec![Part { rva: 0, bytes: game.clone(), code: true, written: false }], imports: HashMap::new() };
    (Fake { game, loose: vec![0; 0x1000] }, image)
}

fn far(to: usize) -> Vec<u8> {
    [&FAR[..], &to.to_le_bytes()].concat()
}

impl Fake {
    fn jump(&mut self, at: usize, to: usize) {
        let by = (to as i64 - (GAME + at + 5) as i64) as i32;
        self.game[at] = 0xE9;
        self.game[at + 1..at + 5].copy_from_slice(&by.to_le_bytes());
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.loose[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// As MinHook has it: the first five bytes, the way on, the relay.
    fn slot(&mut self, at: usize, first: &[u8], relay: usize) {
        let on = if first.is_empty() { Vec::new() } else { far(GAME + AT + first.len()) };
        self.put(at, &[first, &on, &far(relay)].concat());
    }

    fn planned(&self, image: &Image) -> (Plan, Vec<u8>) {
        let mut stub = Vec::new();
        let slots = kept(self, &[LOOSE..LOOSE + self.loose.len()]);
        let plan = plan(self, image, &slots, &|_, _| Some(HOST), &mut |_, make| { stub = make(LOOSE + 0x800)?; Some(LOOSE + 0x800) });
        (plan, stub)
    }

    fn done(&mut self, plan: &Plan) {
        for e in &plan.edits {
            let (base, bytes) = if e.at >= GAME { (GAME, &mut self.game) } else { (LOOSE, &mut self.loose) };
            assert_eq!(bytes[e.at - base..][..e.now.len()], e.now);
            bytes[e.at - base..][..e.then.len()].copy_from_slice(&e.then);
        }
    }
}

#[test]
fn a_mods_jump_is_taken_out_of_the_game() {
    let (mut m, image) = fake();
    m.slot(0, &FUNCTION[..5], MOD + 0x10);
    m.jump(AT, LOOSE + 19);
    let (plan, _) = m.planned(&image);
    assert!(plan.stuck.is_empty() && plan.other.is_empty() && plan.edits.len() == 1, "{plan:?}");
    m.done(&plan);
    assert_eq!(m.game, image.parts[0].bytes);
}

#[test]
fn a_mod_is_found_behind_code_that_calls_it() {
    let (mut m, image) = fake();
    // `push rax; mov rax, mod; call rax; pop rax`, and the way back.
    let mut thunk = vec![0x50, 0x48, 0xB8];
    thunk.extend((MOD + 0x40).to_le_bytes());
    thunk.extend([0xFF, 0xD0, 0x58]);
    thunk.extend(far(GAME + AT + 5));
    m.put(0x200, &thunk);
    m.jump(AT, LOOSE + 0x200);
    // And one with a short jump at its beginning to a longer one before it.
    m.jump(0x300 - 5, LOOSE + 0x200);
    m.game[0x300..0x302].copy_from_slice(&[0xEB, 0xF9]);
    let (plan, _) = m.planned(&image);
    assert_eq!((plan.stuck.len(), plan.other.len()), (0, 0));
    m.done(&plan);
    assert_eq!(m.game, image.parts[0].bytes);
}

#[test]
fn what_changes_the_game_otherwise_is_left() {
    let (mut m, image) = fake();
    m.jump(AT, GAME + 0x500);
    m.game[0x400] = 0x90;
    let (plan, _) = m.planned(&image);
    assert!(plan.edits.is_empty() && plan.other.len() == 2);
}

#[test]
fn the_host_keeps_a_function_it_had_before_the_mod() {
    let (mut m, image) = fake();
    m.slot(0, &FUNCTION[..5], HOST + 0x10);
    m.jump(AT, LOOSE + 19);
    let before = m.game.clone();
    m.slot(0x40, &[], MOD + 0x10);
    m.jump(AT, LOOSE + 0x40);
    let (plan, _) = m.planned(&image);
    m.done(&plan);
    assert_eq!(m.game, before);
    assert_eq!(leads(&m, LOOSE + 19), None);
}

#[test]
fn the_host_goes_on_to_the_game_where_the_mod_was_first() {
    let (mut m, image) = fake();
    m.slot(0x40, &FUNCTION[..5], MOD + 0x10);
    // The host found the mod's jump there, and its own way on is to the mod.
    m.put(0, &far(LOOSE + 0x40 + 19));
    m.put(14, &far(HOST + 0x10));
    m.jump(AT, LOOSE + 14);
    let game = m.game.clone();
    let (plan, stub) = m.planned(&image);
    assert!(plan.stuck.is_empty() && plan.edits.len() == 1, "{plan:?}");
    m.done(&plan);
    assert_eq!(m.game, game);
    assert_eq!(m.word(LOOSE + 6), Some(LOOSE + 0x800));
    assert_eq!((&stub[..5], &stub[5..]), (&FUNCTION[..5], &far(GAME + AT + 5)[..]));
}

#[test]
fn moved_code_still_reads_what_it_read() {
    let (_, image) = fake();
    let to = LOOSE + 0x800;
    let code = moved(&image, GAME + AT, 9, to).unwrap();
    let by = i32::from_le_bytes(code[11..15].try_into().unwrap());
    assert_eq!((to + 15).wrapping_add_signed(by as isize), GAME + AT + 15 + 0x100);
    assert_eq!(code[15..], far(GAME + AT + 15));
}

#[test]
fn an_import_and_a_table_get_their_own_back() {
    let (m, mut image) = fake();
    let words = |all: [usize; 4]| all.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    image.parts = vec![Part { rva: 0, bytes: words([0x1234, GAME + 0x10, 7, 0]), code: false, written: false }];
    image.imports.insert(0, ("user32.dll".into(), ImportSymbol::Ordinal(1)));
    let now = words([MOD + 1, MOD + 2, 8, MOD + 3]);
    let mut plan = Plan::default();
    data(&m, &image, &image.parts[0], &now, &|_, _| Some(HOST), &mut plan);
    assert_eq!(plan.edits.iter().map(|e| (e.at - GAME, e.then.clone())).collect::<Vec<_>>(), [(0, HOST.to_le_bytes().to_vec()), (8, (GAME + 0x10).to_le_bytes().to_vec())]);
    // Nobody knows what stood in the last before: in what is never written that is one too many, else it is only noted.
    assert_eq!(plan.stuck, [0]);
}
