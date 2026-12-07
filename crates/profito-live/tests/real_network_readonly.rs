//! READ-ONLY checks against the real network. `#[ignore]`: run with
//! `cargo test -p profito-live --test real_network_readonly -- --ignored --nocapture`.
//! It NEVER sends a transaction and uses a freshly generated throwaway key with no funds: Jupiter quotes and builds a
//! swap for that pubkey, our parser + signing guard must accept it, and our ATA derivation must match the one in the
//! transaction. Then the RPC simulates it (expected to fail for lack of funds: we only print the outcome).
use profito_live::limits::USDC_MINT;
use profito_solana::{Jupiter, Priority, Rpc};
use profito_wallet::build::ata_address;
use profito_wallet::tx::{b58, parse_tx, pk, SignPolicy, TOKEN, WSOL};
use profito_wallet::Wallet;

#[tokio::test]
#[ignore]
async fn jupiter_swap_passes_our_guard_and_ata_matches() {
    let w = Wallet::throwaway();
    let jup = Jupiter::new(profito_solana::jupiter::DEFAULT_BASE, None).unwrap();
    // sell-side example: 1 USDC -> SOL, quoted for a wallet that holds nothing (building the tx needs no funds)
    let q = jup.quote(USDC_MINT, WSOL, 1_000_000, 300).await.expect("quote");
    let built = jup.swap(&q, &w.address(), &Priority { level: "high".into(), max_lamports: 200_000 }).await.expect("swap build");
    let report = w.check_transaction(&built.tx, &SignPolicy::swap(100_000_000, 200_000)).expect("our guard accepts a genuine Jupiter swap");
    println!("guard ok: {report:?}");
    let (_, msg) = parse_tx(&built.tx).unwrap();
    let ata = ata_address(&w.pubkey(), &pk(USDC_MINT).unwrap(), &pk(TOKEN).unwrap());
    let found = msg.keys.contains(&ata);
    assert!(found, "our derived USDC ATA {} is not among the transaction accounts", b58(&ata));
    println!("ATA derivation matches the account Jupiter put in the transaction");
    let rpc = Rpc::new("https://api.mainnet-beta.solana.com").unwrap();
    match rpc.simulate(&built.tx, &[]).await {
        Ok(s) => println!("simulate ok: {s:?}"),
        Err(e) => println!("simulate refused as expected for an empty throwaway wallet: {e}"),
    }
}
