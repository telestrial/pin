//! Delete every object in one Sia account, so an e2e run starts from data the current
//! code wrote rather than whatever an older version left behind.
//!
//! `cargo run -p pin-sia --example wipe_account -- <app key hex> <indexer url>`
//!
//! Exits non-zero when anything is left, so the run that called it stops rather than
//! testing against a half-wiped account. The settings locator on the DHT is left to
//! expire: once the scope holds nothing, a restore reads the account as having
//! published no snapshot.

use pin_sia::Session;

// Rounds of deletes before giving up on an object. A delete that fails is usually a
// host that did not answer, and the next round goes to it again.
const ROUNDS: usize = 3;

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(key), Some(indexer)) = (args.next(), args.next()) else {
        eprintln!("usage: wipe_account <app key hex> <indexer url>");
        std::process::exit(2);
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    if let Err(e) = rt.block_on(wipe(&key, &indexer)) {
        eprintln!("wipe_account: {e}");
        std::process::exit(1);
    }
}

async fn wipe(key: &str, indexer: &str) -> Result<(), String> {
    let session = Session::new();
    if !session.connect(key, indexer).await? {
        return Err("the indexer does not recognise this app key".into());
    }
    let mut ids: Vec<String> = session
        .list_pinned_objects()
        .await?
        .into_iter()
        .map(|o| o.id)
        .collect();
    println!("wipe_account: {} object(s)", ids.len());
    for round in 1..=ROUNDS {
        if ids.is_empty() {
            break;
        }
        let reclaimed = session.reclaim(ids).await;
        println!(
            "wipe_account: round {round}: deleted {}, failed {}",
            reclaimed.deleted,
            reclaimed.failed.len()
        );
        if let Err(e) = reclaimed.pruned {
            println!("wipe_account: prune failed: {e}");
        }
        ids = reclaimed.failed.into_iter().map(|(id, _)| id).collect();
    }
    if !ids.is_empty() {
        return Err(format!("{} object(s) could not be deleted", ids.len()));
    }
    let left = session.list_pinned_objects().await?.len();
    if left > 0 {
        return Err(format!("{left} object(s) still listed after deleting"));
    }
    println!("wipe_account: account is empty");
    Ok(())
}
