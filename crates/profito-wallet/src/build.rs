//! Transactions we build ourselves (Retirar): SOL and SPL-token transfers. Legacy message format.
use crate::tx::*;
use crate::{Error, Result};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct Meta {
    pub key: Pubkey,
    pub signer: bool,
    pub writable: bool,
}
impl Meta {
    pub fn new(key: Pubkey, signer: bool, writable: bool) -> Meta {
        Meta { key, signer, writable }
    }
}
#[derive(Debug, Clone)]
pub struct Instruction {
    pub program: Pubkey,
    pub accounts: Vec<Meta>,
    pub data: Vec<u8>,
}

fn short(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// Compiles instructions into a legacy message (account ordering and header as the runtime expects).
pub fn compile_legacy(payer: &Pubkey, ixs: &[Instruction], blockhash: [u8; 32]) -> Vec<u8> {
    let mut metas: Vec<Meta> = vec![Meta::new(*payer, true, true)];
    let mut add = |m: &Meta| match metas.iter_mut().find(|x| x.key == m.key) {
        Some(x) => {
            x.signer |= m.signer;
            x.writable |= m.writable;
        }
        None => metas.push(m.clone()),
    };
    for ix in ixs {
        for m in &ix.accounts {
            add(m);
        }
        add(&Meta::new(ix.program, false, false));
    }
    let bucket = |m: &Meta| match (m.signer, m.writable) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    };
    let mut ordered: Vec<Meta> = metas.clone();
    ordered.sort_by_key(|m| if m.key == *payer { -1 } else { bucket(m) }); // stable
    let signers = ordered.iter().filter(|m| m.signer).count() as u8;
    let ro_signed = ordered.iter().filter(|m| m.signer && !m.writable).count() as u8;
    let ro_unsigned = ordered.iter().filter(|m| !m.signer && !m.writable).count() as u8;
    let idx = |k: &Pubkey| ordered.iter().position(|m| m.key == *k).expect("collected") as u8;
    let mut out = vec![signers, ro_signed, ro_unsigned];
    short(&mut out, ordered.len());
    for m in &ordered {
        out.extend_from_slice(&m.key);
    }
    out.extend_from_slice(&blockhash);
    short(&mut out, ixs.len());
    for ix in ixs {
        out.push(idx(&ix.program));
        short(&mut out, ix.accounts.len());
        out.extend(ix.accounts.iter().map(|m| idx(&m.key)));
        short(&mut out, ix.data.len());
        out.extend_from_slice(&ix.data);
    }
    out
}

/// Message -> transaction with one empty signature slot (what `Wallet::sign_transaction` takes).
pub fn unsigned_tx(message: &[u8]) -> Vec<u8> {
    let mut v = vec![1u8];
    v.extend_from_slice(&[0u8; 64]);
    v.extend_from_slice(message);
    v
}

pub fn system_transfer(from: &Pubkey, to: &Pubkey, lamports: u64) -> Instruction {
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend_from_slice(&lamports.to_le_bytes());
    Instruction { program: pk(SYSTEM).expect("const"), accounts: vec![Meta::new(*from, true, true), Meta::new(*to, false, true)], data }
}

pub fn compute_unit_limit(units: u32) -> Instruction {
    let mut data = vec![2u8];
    data.extend_from_slice(&units.to_le_bytes());
    Instruction { program: pk(COMPUTE_BUDGET).expect("const"), accounts: vec![], data }
}
pub fn compute_unit_price(micro_lamports: u64) -> Instruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction { program: pk(COMPUTE_BUDGET).expect("const"), accounts: vec![], data }
}

/// Program-derived address (Solana's `find_program_address`).
pub fn find_program_address(seeds: &[&[u8]], program: &Pubkey) -> Option<(Pubkey, u8)> {
    for bump in (0..=255u8).rev() {
        let mut h = Sha256::new();
        for s in seeds {
            h.update(s);
        }
        h.update([bump]);
        h.update(program);
        h.update(b"ProgramDerivedAddress");
        let out: [u8; 32] = h.finalize().into();
        // A PDA must NOT be a valid ed25519 point.
        if ed25519_dalek::VerifyingKey::from_bytes(&out).is_err() {
            return Some((out, bump));
        }
    }
    None
}

/// Associated token account of `owner` for `mint` under `token_program`.
pub fn ata_address(owner: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Pubkey {
    let ata = pk(ATA).expect("const");
    find_program_address(&[owner, token_program, mint], &ata).expect("a bump exists").0
}

/// CreateIdempotent: safe to include even if the account exists.
pub fn ata_create_idempotent(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Instruction {
    let ata = ata_address(owner, mint, token_program);
    Instruction {
        program: pk(ATA).expect("const"),
        accounts: vec![Meta::new(*payer, true, true), Meta::new(ata, false, true), Meta::new(*owner, false, false), Meta::new(*mint, false, false), Meta::new(pk(SYSTEM).expect("const"), false, false), Meta::new(*token_program, false, false)],
        data: vec![1],
    }
}

pub fn token_transfer_checked(token_program: &Pubkey, source: &Pubkey, mint: &Pubkey, dest: &Pubkey, owner: &Pubkey, amount: u64, decimals: u8) -> Instruction {
    let mut data = vec![12u8];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(decimals);
    Instruction { program: *token_program, accounts: vec![Meta::new(*source, false, true), Meta::new(*mint, false, false), Meta::new(*dest, false, true), Meta::new(*owner, true, false)], data }
}

/// What the withdraw flow needs to build a transfer. All inputs come from RPC; this module does no I/O.
pub struct TokenSend<'a> {
    pub owner: &'a Pubkey,
    pub to_wallet: &'a Pubkey,
    pub mint: &'a Pubkey,
    pub token_program: &'a Pubkey,
    pub amount_raw: u64,
    pub decimals: u8,
    pub blockhash: [u8; 32],
    pub priority_micro_lamports: u64,
}

/// Unsigned transaction + the destination token account (for the guard). Creates the recipient's account if needed
/// (idempotent: harmless if it exists; costs ~0.002 SOL rent paid by the sender).
pub fn build_token_send(s: &TokenSend) -> Result<(Vec<u8>, Pubkey)> {
    if s.amount_raw == 0 {
        return Err(Error::Other("amount is zero".into()));
    }
    let src = ata_address(s.owner, s.mint, s.token_program);
    let dst = ata_address(s.to_wallet, s.mint, s.token_program);
    let mut ixs = vec![compute_unit_limit(60_000)];
    if s.priority_micro_lamports > 0 {
        ixs.push(compute_unit_price(s.priority_micro_lamports));
    }
    ixs.push(ata_create_idempotent(s.owner, s.to_wallet, s.mint, s.token_program));
    ixs.push(token_transfer_checked(s.token_program, &src, s.mint, &dst, s.owner, s.amount_raw, s.decimals));
    Ok((unsigned_tx(&compile_legacy(s.owner, &ixs, s.blockhash)), dst))
}

pub fn build_sol_send(from: &Pubkey, to: &Pubkey, lamports: u64, blockhash: [u8; 32]) -> Vec<u8> {
    unsigned_tx(&compile_legacy(from, &[system_transfer(from, to, lamports)], blockhash))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Wallet;

    #[test]
    fn compiled_messages_parse_back_with_the_right_header_and_order() {
        let w = Wallet::throwaway();
        let to = Wallet::throwaway().pubkey();
        let raw = build_sol_send(&w.pubkey(), &to, 5, [1; 32]);
        let (start, m) = parse_tx(&raw).unwrap();
        assert_eq!(start, 65);
        assert_eq!(m.num_signers, 1);
        assert_eq!(m.keys, vec![w.pubkey(), to, pk(SYSTEM).unwrap()]);
        assert_eq!(m.ixs.len(), 1);
        assert_eq!(m.ixs[0].data, [2, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn token_send_builds_a_guard_approved_transaction() {
        let w = Wallet::throwaway();
        let to = Wallet::throwaway().pubkey();
        let (mint, tp) = (pk(USDC).unwrap(), pk(TOKEN).unwrap());
        let (raw, dst) = build_token_send(&TokenSend { owner: &w.pubkey(), to_wallet: &to, mint: &mint, token_program: &tp, amount_raw: 1_500_000, decimals: 6, blockhash: [3; 32], priority_micro_lamports: 1000 }).unwrap();
        assert_eq!(dst, ata_address(&to, &mint, &tp));
        let ok = SignPolicy::withdraw(10_000_000, None, vec![dst]);
        let s = w.sign_transaction(&raw, &ok).unwrap();
        assert_eq!(s.report.accounts_created, 1);
        // the same transaction is refused if the approved destination differs (e.g. a swapped address)
        let bad = SignPolicy::withdraw(10_000_000, None, vec![Wallet::throwaway().pubkey()]);
        assert!(w.sign_transaction(&raw, &bad).is_err());
        // and a swap policy never allows a token transfer at all
        assert!(w.sign_transaction(&raw, &SignPolicy::swap(10_000_000, 1_000_000)).is_err());
    }

    #[test]
    fn pda_is_off_curve_and_deterministic() {
        let (owner, mint, tp) = (Wallet::throwaway().pubkey(), pk(USDC).unwrap(), pk(TOKEN).unwrap());
        let a = ata_address(&owner, &mint, &tp);
        assert_eq!(a, ata_address(&owner, &mint, &tp));
        assert!(ed25519_dalek::VerifyingKey::from_bytes(&a).is_err());
        assert_ne!(a, ata_address(&owner, &mint, &pk(TOKEN_2022).unwrap()));
    }
}
