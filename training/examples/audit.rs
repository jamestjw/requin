use std::{collections::HashSet, fs, mem::offset_of, path::Path};

use blake2::{Blake2b, Digest, digest::consts::U32};
use bullet_lib::game::formats::bulletformat::ChessBoard;

const SCALES: [f64; 7] = [50., 75., 100., 150., 200., 300., 400.];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_none() {
        return Err("usage: audit RUN [RUN ...]".into());
    }
    println!(
        "attempt\tactor\tfresh\trepeat_pct\tneg_pct\tzero_pct\tpos_pct\tabs_le100_pct\tabs_ge1000_pct\tfavored_expected_pct\tfavored_actual_pct\tbrier50\tbrier75\tbrier100\tbrier150\tbrier200\tbrier300\tbrier400"
    );
    for root in args {
        let root = Path::new(&root);
        for n in 1.. {
            let dir = root.join(format!("attempt-{n:05}"));
            if !dir.try_exists()? {
                break;
            }
            let info: serde_json::Value =
                serde_json::from_slice(&fs::read(dir.join("result.json"))?)?;
            let bytes = fs::read(dir.join("fresh.bin"))?;
            let (records, rest) = bytes.as_chunks::<{ size_of::<ChessBoard>() }>();
            if !rest.is_empty()
                || records.is_empty()
                || info["fresh"] != records.len()
                || info["shard"] != format!("{:x}", Blake2b::<U32>::digest(&bytes))
            {
                return Err(format!("inconsistent shard: {}", dir.display()).into());
            }
            let mut boards = HashSet::new();
            let mut counts = [0usize; 5];
            let mut losses = [0.; SCALES.len()];
            let (mut expected, mut actual) = (0., 0.);
            for row in records {
                let i = offset_of!(ChessBoard, score);
                boards.insert(&row[..i]);
                let score = i16::from_ne_bytes([row[i], row[i + 1]]);
                let cp = f64::from(score);
                let result = f64::from(row[offset_of!(ChessBoard, result)]) / 2.;
                if result > 1. {
                    return Err("invalid outcome".into());
                }
                counts[(score.signum() + 1) as usize] += 1;
                counts[3] += usize::from(cp.abs() <= 100.);
                counts[4] += usize::from(cp.abs() >= 1000.);
                if cp != 0. {
                    expected += 1. / (1. + (-cp.abs() / 200.).exp());
                    actual += if cp > 0. { result } else { 1. - result };
                }
                for (loss, scale) in losses.iter_mut().zip(SCALES) {
                    *loss += (1. / (1. + (-cp / scale).exp()) - result).powi(2);
                }
            }
            let total = records.len() as f64;
            let actor = info["actor"].as_str().ok_or("missing actor")?;
            print!(
                "{n}\t{actor}\t{}\t{:.2}",
                records.len(),
                100. * (1. - boards.len() as f64 / total)
            );
            for count in counts {
                print!("\t{:.2}", 100. * count as f64 / total);
            }
            let nonzero = total - counts[1] as f64;
            if nonzero > 0. {
                print!(
                    "\t{:.2}\t{:.2}",
                    100. * expected / nonzero,
                    100. * actual / nonzero
                );
            } else {
                print!("\tNA\tNA");
            }
            for loss in losses {
                print!("\t{:.5}", loss / total);
            }
            println!();
        }
    }
    Ok(())
}
