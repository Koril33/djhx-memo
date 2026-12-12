//! Offline publishing check using exactly the clients' pinned catalog verifier.
use std::io::Read;

fn main() {
    let result = (|| {
        let mut args = std::env::args().skip(1);
        let first = args.next().ok_or("missing envelope path")?;
        let cli = first == "--cli";
        let path = if cli {
            args.next().ok_or("missing envelope path")?
        } else {
            first
        };
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| {
                f.take(djhx_memo_core::MAX_CATALOG_BYTES + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "UPDATE_STORAGE")?;
        let sequence = if cli {
            djhx_memo_core::cli_update::verify_catalog(&bytes, djhx_memo_core::cli_update::WINDOWS)?
                .sequence
                .to_string()
        } else {
            djhx_memo_core::validate_published_catalog(&bytes)?
        };
        while let Some(flag) = args.next() {
            if flag != "--asset" {
                return Err("invalid asset arguments".to_string());
            }
            let target = args.next().ok_or("missing target")?;
            let file = args.next().ok_or("missing asset")?;
            let path = std::path::Path::new(&file);
            if cli {
                djhx_memo_core::cli_update::verify_catalog(&bytes, &target)?.verify_asset(path)?;
            } else {
                djhx_memo_core::validate_published_asset(&bytes, &target, path)?;
            }
        }
        Ok(sequence)
    })();
    match result {
        Ok(sequence) => println!("Verified update catalog sequence {sequence}"),
        Err(code) => {
            eprintln!("{code}");
            std::process::exit(1);
        }
    }
}
