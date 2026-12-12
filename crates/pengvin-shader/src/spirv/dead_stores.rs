//! Drops a store to a function variable that a later store to it in the same block overwrites
//! before anything reads it. Registers are function variables stored at every write, so a register
//! written twice in a block is stored twice.

use std::collections::{HashMap, HashSet};

use super::ops::*;

/// Removes the overwritten stores from every function of a finished module.
pub(super) fn drop_overwritten_stores(
    words: &mut Vec<u32>,
    owners: Option<&mut Vec<super::op_tally::Key>>,
) {
    let mut dead = Vec::new();
    let mut at = 5;
    while at < words.len() {
        if words[at] & 0xffff == OP_FUNCTION {
            let end = function_end(words, at);
            overwritten_in(words, at, end, &mut dead);
            at = end;
        } else {
            at += (words[at] >> 16) as usize;
        }
    }
    if dead.is_empty() {
        return;
    }
    let dead: HashSet<usize> = dead.into_iter().collect();
    let mut out = Vec::with_capacity(words.len());
    let mut out_owners = owners.as_ref().map(|o| Vec::with_capacity(o.len()));
    let mut at = 0;
    let mut k = 0;
    out.extend_from_slice(&words[..5]);
    at += 5;
    while at < words.len() {
        let len = (words[at] >> 16) as usize;
        if !dead.contains(&at) {
            out.extend_from_slice(&words[at..at + len]);
            if let (Some(dst), Some(src)) = (out_owners.as_mut(), owners.as_ref()) {
                dst.push(src[k]);
            }
        }
        at += len;
        k += 1;
    }
    *words = out;
    if let (Some(dst), Some(src)) = (owners, out_owners) {
        *dst = src;
    }
}

fn function_end(words: &[u32], mut at: usize) -> usize {
    while words[at] & 0xffff != OP_FUNCTION_END {
        at += (words[at] >> 16) as usize;
    }
    at + (words[at] >> 16) as usize
}

fn instructions(words: &[u32], from: usize, to: usize) -> impl Iterator<Item = (usize, u32, &[u32])> {
    let mut at = from;
    std::iter::from_fn(move || {
        (at < to).then(|| {
            let len = (words[at] >> 16) as usize;
            let inst = (at, words[at] & 0xffff, &words[at + 1..at + len]);
            at += len;
            inst
        })
    })
}

fn overwritten_in(words: &[u32], from: usize, to: usize, dead: &mut Vec<usize>) {
    // Function variables whose id is used only as the pointer of a load or a store: nothing else
    // reaches their memory (no access chain, no call argument, no copy).
    let mut vars: HashSet<u32> = instructions(words, from, to)
        .filter(|&(_, op, a)| op == OP_VARIABLE && a[2] == SC_FUNCTION)
        .map(|(_, _, a)| a[1])
        .collect();
    for (_, op, a) in instructions(words, from, to) {
        let (before, after) = match op {
            OP_VARIABLE => (&a[..0], &a[..0]),
            OP_LOAD => (&a[..2], &a[3..]),
            OP_STORE => (&a[..0], &a[1..]),
            _ => (a, &a[..0]),
        };
        for id in before.iter().chain(after) {
            vars.remove(id);
        }
    }
    // The last store to each variable in the current block, not read since.
    let mut pending: HashMap<u32, usize> = HashMap::new();
    for (at, op, a) in instructions(words, from, to) {
        match op {
            OP_LABEL | OP_FUNCTION_CALL => pending.clear(),
            OP_LOAD => {
                pending.remove(&a[2]);
            }
            OP_STORE if vars.contains(&a[0]) => {
                if let Some(earlier) = pending.insert(a[0], at) {
                    dead.push(earlier);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(op: u32, operands: &[u32]) -> Vec<u32> {
        let mut words = vec![((operands.len() as u32 + 1) << 16) | op];
        words.extend_from_slice(operands);
        words
    }

    #[test]
    fn a_store_read_through_an_access_chain_before_the_next_store_stays() {
        // %10 = variable; store %10 A; %11 = access chain %10 0; load %11; store %10 B
        let (ptr_ty, elem_ptr_ty, u32_ty, var, chain, loaded, zero, a, b) = (1, 2, 3, 10, 11, 12, 20, 21, 22);
        let body = [
            inst(OP_FUNCTION, &[u32_ty, 30, 0, 31]),
            inst(OP_LABEL, &[32]),
            inst(OP_VARIABLE, &[ptr_ty, var, SC_FUNCTION]),
            inst(OP_STORE, &[var, a]),
            inst(OP_ACCESS_CHAIN, &[elem_ptr_ty, chain, var, zero]),
            inst(OP_LOAD, &[u32_ty, loaded, chain]),
            inst(OP_STORE, &[var, b]),
            inst(OP_RETURN_VALUE, &[loaded]),
            inst(OP_FUNCTION_END, &[]),
        ];
        let mut words = vec![0x0723_0203, 0x0001_0600, 0, 40, 0];
        words.extend(body.iter().flatten());
        let before = words.clone();
        drop_overwritten_stores(&mut words, None);
        assert_eq!(words, before);
    }
}
