//! Parsing and guarding Solana transactions before we sign them.
//!
//! A swap transaction is built by a remote service (Jupiter). We never sign it blindly: we decode it, and refuse
//! anything that is not a plain swap for THIS wallet: wrong fee payer, programs outside the allow-list, token
//! transfers/approvals/authority changes at top level, too much SOL leaving, an absurd priority fee.
//! (What the swap program does internally is checked separately, by simulating and comparing balances.)
use crate::keys::Wallet;
use crate::{Error, Result};

pub type Pubkey = [u8; 32];

pub const SYSTEM: &str = "11111111111111111111111111111111";
pub const TOKEN: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const TOKEN_2022: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
pub const ATA: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const COMPUTE_BUDGET: &str = "ComputeBudget111111111111111111111111111111";
pub const JUPITER_V6: &str = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4";
pub const WSOL: &str = "So11111111111111111111111111111111111111112";
pub const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

/// Rent of one token account (approx., Token-2022 can need a little more): counted as SOL out per account we create.
const ATA_RENT_LAMPORTS: u64 = 2_500_000;
const DEFAULT_CU_LIMIT: u64 = 200_000;

pub fn pk(s: &str) -> Result<Pubkey> {
    let v = bs58::decode(s.trim()).into_vec().map_err(|_| Error::BadAddress("not base58".into()))?;
    v.try_into().map_err(|_| Error::BadAddress("must be 32 bytes".into()))
}
/// Ordinary wallets are points on the ed25519 curve; program-derived addresses (token accounts, vaults) are not.
pub fn is_on_curve(p: &Pubkey) -> bool {
    ed25519_dalek::VerifyingKey::from_bytes(p).is_ok()
}
pub fn b58(p: &Pubkey) -> String {
    bs58::encode(p).into_string()
}

#[derive(Debug, Clone)]
pub struct Ix {
    pub program_idx: u8,
    pub accounts: Vec<u8>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub versioned: bool,
    pub num_signers: u8,
    pub keys: Vec<Pubkey>,
    pub ixs: Vec<Ix>,
    pub lookups: usize,
}
impl Message {
    pub fn program(&self, ix: &Ix) -> Option<&Pubkey> {
        self.keys.get(ix.program_idx as usize)
    }
    pub fn account(&self, ix: &Ix, n: usize) -> Option<&Pubkey> {
        ix.accounts.get(n).and_then(|i| self.keys.get(*i as usize))
    }
}

struct Rd<'a>(&'a [u8], usize);
impl<'a> Rd<'a> {
    fn u8(&mut self) -> Result<u8> {
        let b = *self.0.get(self.1).ok_or_else(|| Error::Malformed("truncated".into()))?;
        self.1 += 1;
        Ok(b)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.0.get(self.1..self.1 + n).ok_or_else(|| Error::Malformed("truncated".into()))?;
        self.1 += n;
        Ok(s)
    }
    fn short(&mut self) -> Result<usize> {
        let (mut v, mut shift) = (0usize, 0);
        loop {
            let b = self.u8()?;
            v |= ((b & 0x7f) as usize) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
            if shift > 14 {
                return Err(Error::Malformed("bad length".into()));
            }
        }
    }
}

/// Splits a serialized transaction into (signature slots, message bytes) and decodes the message.
pub fn parse_tx(bytes: &[u8]) -> Result<(usize, Message)> {
    let mut r = Rd(bytes, 0);
    let nsig = r.short()?;
    if nsig == 0 || nsig > 8 {
        return Err(Error::Malformed("bad signature count".into()));
    }
    r.take(nsig * 64)?;
    let start = r.1;
    let msg = parse_message(&bytes[start..])?;
    Ok((start, msg))
}

pub fn parse_message(bytes: &[u8]) -> Result<Message> {
    let mut r = Rd(bytes, 0);
    let first = r.u8()?;
    let versioned = first & 0x80 != 0;
    let num_signers = if versioned {
        if first & 0x7f != 0 {
            return Err(Error::Malformed("unsupported transaction version".into()));
        }
        r.u8()?
    } else {
        first
    };
    r.take(2)?; // readonly signed / readonly unsigned counts
    let nkeys = r.short()?;
    let mut keys = Vec::with_capacity(nkeys);
    for _ in 0..nkeys {
        keys.push(r.take(32)?.try_into().expect("32 bytes"));
    }
    r.take(32)?; // recent blockhash
    let nix = r.short()?;
    let mut ixs = Vec::with_capacity(nix);
    for _ in 0..nix {
        let program_idx = r.u8()?;
        let na = r.short()?;
        let accounts = r.take(na)?.to_vec();
        let nd = r.short()?;
        let data = r.take(nd)?.to_vec();
        ixs.push(Ix { program_idx, accounts, data });
    }
    let mut lookups = 0;
    if versioned {
        lookups = r.short()?;
        for _ in 0..lookups {
            r.take(32)?;
            let w = r.short()?;
            r.take(w)?;
            let ro = r.short()?;
            r.take(ro)?;
        }
    }
    if r.1 != bytes.len() {
        return Err(Error::Malformed("trailing bytes".into()));
    }
    Ok(Message { versioned, num_signers, keys, ixs, lookups })
}

/// What a transaction is allowed to do. Built by the caller (the live engine or the withdraw flow), never by the AI.
#[derive(Debug, Clone)]
pub struct SignPolicy {
    /// Programs that may appear as a top-level instruction (the System, Token, ATA and ComputeBudget programs are
    /// always handled by the dedicated rules below; list them here to allow them at all).
    pub allowed_programs: Vec<Pubkey>,
    /// SOL leaving the wallet in this transaction (system transfers, new accounts, ATA rent), in lamports.
    pub max_lamports_out: u64,
    /// Most the priority fee (compute units x price) may cost, in lamports.
    pub max_priority_lamports: u64,
    /// `Some(list)`: top-level token `TransferChecked` is allowed, only to these token accounts (Retirar).
    /// `None`: no token transfers at all (swaps).
    pub token_transfer_dests: Option<Vec<Pubkey>>,
    /// System transfers out of the wallet are allowed only to these addresses (Retirar). `None` = to any address,
    /// still bounded by `max_lamports_out` (wSOL wrapping in swaps goes to the wallet's own token account).
    pub system_transfer_dests: Option<Vec<Pubkey>>,
    /// May the transaction create token accounts owned by someone else (Retirar to a new recipient)?
    pub ata_for_others: bool,
}

impl SignPolicy {
    /// Policy for a Jupiter swap.
    pub fn swap(max_lamports_out: u64, max_priority_lamports: u64) -> SignPolicy {
        let allowed = [SYSTEM, TOKEN, TOKEN_2022, ATA, COMPUTE_BUDGET, JUPITER_V6].iter().map(|s| pk(s).expect("const")).collect();
        SignPolicy { allowed_programs: allowed, max_lamports_out, max_priority_lamports, token_transfer_dests: None, system_transfer_dests: None, ata_for_others: false }
    }
    /// Policy for a withdrawal we built ourselves.
    pub fn withdraw(max_lamports_out: u64, sol_dest: Option<Pubkey>, token_dests: Vec<Pubkey>) -> SignPolicy {
        let allowed = [SYSTEM, TOKEN, TOKEN_2022, ATA, COMPUTE_BUDGET].iter().map(|s| pk(s).expect("const")).collect();
        SignPolicy { allowed_programs: allowed, max_lamports_out, max_priority_lamports: 100_000, token_transfer_dests: Some(token_dests), system_transfer_dests: sol_dest.map(|d| vec![d]).or(Some(vec![])), ata_for_others: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TxReport {
    pub lamports_out: u64,
    pub priority_lamports: u64,
    pub accounts_created: u32,
    pub instructions: usize,
}

fn guard(why: impl Into<String>) -> Error {
    Error::Guard(why.into())
}

/// The whole safety check. `Ok` = the transaction does nothing outside the policy.
pub fn check_message(msg: &Message, me: &Pubkey, pol: &SignPolicy) -> Result<TxReport> {
    if msg.keys.first() != Some(me) {
        return Err(guard("the fee payer is not this wallet"));
    }
    if msg.num_signers != 1 {
        return Err(guard(format!("needs {} signatures, only the wallet may sign", msg.num_signers)));
    }
    let (system, token, token22, ata, budget) = (pk(SYSTEM)?, pk(TOKEN)?, pk(TOKEN_2022)?, pk(ATA)?, pk(COMPUTE_BUDGET)?);
    let mut rep = TxReport { instructions: msg.ixs.len(), ..Default::default() };
    let (mut cu_limit, mut cu_price) = (None::<u64>, 0u64);
    for ix in &msg.ixs {
        let prog = *msg.program(ix).ok_or_else(|| guard("instruction uses a program from an address table"))?;
        if !pol.allowed_programs.contains(&prog) {
            return Err(guard(format!("program {} is not allowed", b58(&prog))));
        }
        let acc = |n: usize| msg.account(ix, n).copied();
        if prog == system {
            let d = &ix.data;
            let disc = d.get(..4).map(|b| u32::from_le_bytes(b.try_into().expect("4"))).ok_or_else(|| guard("short system instruction"))?;
            let lamports = || d.get(4..12).map(|b| u64::from_le_bytes(b.try_into().expect("8"))).ok_or_else(|| guard("short system instruction"));
            match disc {
                2 => {
                    // Transfer: [from, to]
                    if acc(0) == Some(*me) {
                        if let Some(list) = &pol.system_transfer_dests {
                            if !acc(1).is_some_and(|t| list.contains(&t)) {
                                return Err(guard("SOL would be sent to an address that was not approved"));
                            }
                        }
                        rep.lamports_out = rep.lamports_out.saturating_add(lamports()?);
                    }
                }
                0 => {
                    // CreateAccount: [funder, new]
                    if acc(0) == Some(*me) {
                        rep.lamports_out = rep.lamports_out.saturating_add(lamports()?);
                        rep.accounts_created += 1;
                    }
                }
                other => return Err(guard(format!("system instruction {other} is not allowed"))),
            }
        } else if prog == token || prog == token22 {
            let disc = *ix.data.first().ok_or_else(|| guard("empty token instruction"))?;
            match disc {
                1 | 16 | 18 | 17 => {} // initialize account · sync native
                9 => {
                    // CloseAccount: [account, destination, owner] — rent must come back to us
                    if acc(1) != Some(*me) {
                        return Err(guard("closing a token account would send its balance to someone else"));
                    }
                }
                12 => {
                    // TransferChecked: [source, mint, destination, authority]
                    match &pol.token_transfer_dests {
                        Some(list) if acc(2).is_some_and(|t| list.contains(&t)) => {}
                        _ => return Err(guard("token transfer to an address that was not approved")),
                    }
                }
                other => return Err(guard(format!("token instruction {other} is not allowed"))),
            }
        } else if prog == ata {
            // Create (empty data / 0) or CreateIdempotent (1): [funder, ata, owner, mint, system, token]
            match ix.data.first() {
                None | Some(0) | Some(1) if ix.data.len() <= 1 => {}
                _ => return Err(guard("associated-token instruction is not allowed")),
            }
            if acc(0) != Some(*me) {
                return Err(guard("a token account would be paid for by someone else"));
            }
            if acc(2) != Some(*me) && !pol.ata_for_others {
                return Err(guard("a token account would be created for another owner"));
            }
            rep.lamports_out = rep.lamports_out.saturating_add(ATA_RENT_LAMPORTS);
            rep.accounts_created += 1;
        } else if prog == budget {
            match ix.data.first() {
                Some(2) => cu_limit = ix.data.get(1..5).map(|b| u32::from_le_bytes(b.try_into().expect("4")) as u64),
                Some(3) => cu_price = ix.data.get(1..9).map(|b| u64::from_le_bytes(b.try_into().expect("8"))).unwrap_or(0),
                _ => {}
            }
        }
        // any other allow-listed program (Jupiter) is accepted as is; its effects are checked by simulation.
    }
    rep.priority_lamports = ((cu_limit.unwrap_or(DEFAULT_CU_LIMIT) as u128 * cu_price as u128) / 1_000_000) as u64;
    if rep.lamports_out > pol.max_lamports_out {
        return Err(guard(format!("{:.4} SOL would leave the wallet, above the {:.4} SOL limit per transaction", rep.lamports_out as f64 / 1e9, pol.max_lamports_out as f64 / 1e9)));
    }
    if rep.priority_lamports > pol.max_priority_lamports {
        return Err(guard(format!("priority fee of {} lamports is above the limit of {}", rep.priority_lamports, pol.max_priority_lamports)));
    }
    Ok(rep)
}

/// The signed transaction, ready to send, plus its signature (= the transaction id).
#[derive(Debug)]
pub struct Signed {
    pub bytes: Vec<u8>,
    pub signature: String,
    pub report: TxReport,
}

impl Wallet {
    /// Runs the guard without signing: lets the caller refuse a transaction before spending a simulation on it.
    pub fn check_transaction(&self, tx: &[u8], pol: &SignPolicy) -> Result<TxReport> {
        let (start, msg) = parse_tx(tx)?;
        if start != 65 {
            return Err(guard("expected exactly one signature slot"));
        }
        check_message(&msg, &self.pubkey(), pol)
    }

    /// Guard, then sign. The only function in the program that uses the key to sign a transaction.
    pub fn sign_transaction(&self, tx: &[u8], pol: &SignPolicy) -> Result<Signed> {
        let (start, msg) = parse_tx(tx)?;
        if start != 65 {
            return Err(guard("expected exactly one signature slot"));
        }
        let report = check_message(&msg, &self.pubkey(), pol)?;
        let sig = self.sign(&tx[start..]);
        let mut bytes = Vec::with_capacity(tx.len());
        bytes.push(1);
        bytes.extend_from_slice(&sig);
        bytes.extend_from_slice(&tx[start..]);
        Ok(Signed { bytes, signature: bs58::encode(sig).into_string(), report })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::*;

    fn me() -> Wallet {
        Wallet::throwaway()
    }
    fn other() -> Pubkey {
        Wallet::throwaway().pubkey()
    }
    fn sys() -> Pubkey {
        pk(SYSTEM).unwrap()
    }
    fn tx_of(payer: &Pubkey, ixs: Vec<Instruction>) -> Vec<u8> {
        unsigned_tx(&compile_legacy(payer, &ixs, [7u8; 32]))
    }
    fn swap_pol() -> SignPolicy {
        SignPolicy::swap(100_000_000, 1_000_000)
    }
    fn jup_ix(w: &Wallet) -> Instruction {
        Instruction { program: pk(JUPITER_V6).unwrap(), accounts: vec![Meta::new(w.pubkey(), true, true), Meta::new(other(), false, true)], data: vec![229, 23, 203, 151, 122, 227, 173, 42, 1, 2, 3] }
    }

    #[test]
    fn a_plain_swap_shape_is_signed_and_the_signature_verifies() {
        use ed25519_dalek::{Signature, VerifyingKey};
        let w = me();
        let ixs = vec![
            compute_unit_limit(300_000),
            compute_unit_price(1_000), // 300k * 1000 / 1e6 = 300 lamports
            ata_create_idempotent(&w.pubkey(), &w.pubkey(), &other(), &pk(TOKEN).unwrap()),
            jup_ix(&w),
        ];
        let raw = tx_of(&w.pubkey(), ixs);
        let s = w.sign_transaction(&raw, &swap_pol()).unwrap();
        assert_eq!(s.report.priority_lamports, 300);
        assert_eq!(s.report.accounts_created, 1);
        let vk = VerifyingKey::from_bytes(&w.pubkey()).unwrap();
        let sig = Signature::from_bytes(s.bytes[1..65].try_into().unwrap());
        assert!(vk.verify_strict(&s.bytes[65..], &sig).is_ok());
        assert_eq!(bs58::decode(&s.signature).into_vec().unwrap(), s.bytes[1..65].to_vec());
    }

    #[test]
    fn refuses_foreign_fee_payer_unknown_programs_and_extra_signers() {
        let w = me();
        let stranger = other();
        let e = w.sign_transaction(&tx_of(&stranger, vec![jup_ix(&w)]), &swap_pol()).unwrap_err();
        assert!(e.to_string().contains("fee payer"), "{e}");
        let evil = Instruction { program: other(), accounts: vec![Meta::new(w.pubkey(), true, true)], data: vec![1] };
        let e = w.sign_transaction(&tx_of(&w.pubkey(), vec![evil]), &swap_pol()).unwrap_err();
        assert!(e.to_string().contains("not allowed"), "{e}");
        let two = Instruction { program: pk(JUPITER_V6).unwrap(), accounts: vec![Meta::new(w.pubkey(), true, true), Meta::new(stranger, true, false)], data: vec![] };
        let e = w.sign_transaction(&tx_of(&w.pubkey(), vec![two]), &swap_pol()).unwrap_err();
        assert!(e.to_string().contains("signatures"), "{e}");
    }

    #[test]
    fn sol_out_cap_counts_transfers_and_account_rent() {
        let w = me();
        let pol = SignPolicy::swap(50_000_000, 1_000_000); // 0.05 SOL
        let ok = tx_of(&w.pubkey(), vec![system_transfer(&w.pubkey(), &other(), 40_000_000), jup_ix(&w)]);
        assert!(w.sign_transaction(&ok, &pol).is_ok());
        let too_much = tx_of(&w.pubkey(), vec![system_transfer(&w.pubkey(), &other(), 60_000_000), jup_ix(&w)]);
        let e = w.sign_transaction(&too_much, &pol).unwrap_err();
        assert!(e.to_string().contains("limit per transaction"), "{e}");
        // two transfers that are fine alone but not together
        let split = tx_of(&w.pubkey(), vec![system_transfer(&w.pubkey(), &other(), 30_000_000), system_transfer(&w.pubkey(), &other(), 30_000_000)]);
        assert!(w.sign_transaction(&split, &pol).is_err());
        // rent of created token accounts counts: 21 x 2.5M > 50M
        let many: Vec<_> = (0..21).map(|_| ata_create_idempotent(&w.pubkey(), &w.pubkey(), &other(), &pk(TOKEN).unwrap())).collect();
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), many), &pol).is_err());
    }

    #[test]
    fn swaps_may_not_move_tokens_or_change_authorities() {
        let w = me();
        let tok = pk(TOKEN).unwrap();
        let transfer = Instruction { program: tok, accounts: vec![Meta::new(other(), false, true), Meta::new(other(), false, true), Meta::new(w.pubkey(), true, false)], data: vec![3, 1, 0, 0, 0, 0, 0, 0, 0] };
        let set_auth = Instruction { program: tok, accounts: vec![Meta::new(other(), false, true), Meta::new(w.pubkey(), true, false)], data: vec![6, 2, 1] };
        let approve = Instruction { program: tok, accounts: vec![Meta::new(other(), false, true), Meta::new(other(), false, false), Meta::new(w.pubkey(), true, false)], data: vec![4, 255, 255, 255, 255, 255, 255, 255, 255] };
        let checked = Instruction { program: tok, accounts: vec![Meta::new(other(), false, true), Meta::new(other(), false, false), Meta::new(other(), false, true), Meta::new(w.pubkey(), true, false)], data: vec![12, 1, 0, 0, 0, 0, 0, 0, 0, 6] };
        for bad in [transfer, set_auth, approve, checked] {
            let e = w.sign_transaction(&tx_of(&w.pubkey(), vec![bad]), &swap_pol()).unwrap_err();
            assert!(matches!(e, Error::Guard(_)), "{e}");
        }
        // closing a wSOL account to ourselves is normal; closing it to a stranger is not
        let close = |dest: Pubkey| Instruction { program: tok, accounts: vec![Meta::new(other(), false, true), Meta::new(dest, false, true), Meta::new(w.pubkey(), true, false)], data: vec![9] };
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![close(w.pubkey())]), &swap_pol()).is_ok());
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![close(other())]), &swap_pol()).is_err());
        // system assign / allocate / create-with-seed are refused
        let assign = Instruction { program: sys(), accounts: vec![Meta::new(w.pubkey(), true, true)], data: vec![1, 0, 0, 0, 9, 9, 9, 9] };
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![assign]), &swap_pol()).is_err());
    }

    #[test]
    fn ata_for_someone_else_and_priority_fee_cap() {
        let w = me();
        let for_other = ata_create_idempotent(&w.pubkey(), &other(), &other(), &pk(TOKEN).unwrap());
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![for_other]), &swap_pol()).is_err());
        let pricey = vec![compute_unit_limit(1_400_000), compute_unit_price(5_000_000), jup_ix(&w)]; // 7,000,000 lamports
        let e = w.sign_transaction(&tx_of(&w.pubkey(), pricey), &swap_pol()).unwrap_err();
        assert!(e.to_string().contains("priority fee"), "{e}");
    }

    #[test]
    fn withdrawals_only_to_the_approved_destination() {
        let w = me();
        let (to, evil) = (other(), other());
        let pol = SignPolicy::withdraw(1_000_000_000, Some(to), vec![]);
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![system_transfer(&w.pubkey(), &to, 500_000_000)]), &pol).is_ok());
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![system_transfer(&w.pubkey(), &evil, 500_000_000)]), &pol).is_err());
        assert!(w.sign_transaction(&tx_of(&w.pubkey(), vec![system_transfer(&w.pubkey(), &to, 1_500_000_000)]), &pol).is_err());
    }

    #[test]
    fn malformed_input_is_rejected_not_panicking() {
        let w = me();
        for bad in [vec![], vec![1], vec![1; 70], vec![0, 0, 0]] {
            assert!(w.sign_transaction(&bad, &swap_pol()).is_err());
        }
        let good = tx_of(&w.pubkey(), vec![jup_ix(&w)]);
        for cut in 1..good.len() {
            let _ = w.sign_transaction(&good[..cut], &swap_pol()); // must not panic
        }
        let mut extra = good.clone();
        extra.push(0);
        assert!(w.sign_transaction(&extra, &swap_pol()).is_err());
    }
}
