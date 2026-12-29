//! Mesure : pour chaque PDF donné, ce que la relecture de la page entière trouve.
//!
//! `cargo run --release -p pdf --features tesseract --example relecture -- fichier.pdf...`

use std::time::Instant;

fn main() {
    let lecteur = match ocr::Tesseract::nouveau(ocr::OptionsOcr::default()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("erreur : {e}");
            std::process::exit(1)
        }
    };
    for chemin in std::env::args().skip(1) {
        let octets = match std::fs::read(&chemin) {
            Ok(o) => o,
            Err(e) => {
                println!("{chemin} : {e}");
                continue;
            }
        };
        let depart = Instant::now();
        match pdf::mesurer_relecture(&octets, &lecteur) {
            Err(e) => println!("{chemin} : {e}"),
            Ok(pages) => {
                let duree = depart.elapsed().as_secs_f32();
                for p in pages {
                    println!(
                        "{chemin} | page {} | glyphes {} | tracés {} | petites images {} | mots sûrs {:?} | inexpliqués {} {:?} | structure {:?} | décision : {}",
                        p.page,
                        p.glyphes,
                        p.traces,
                        p.petites_images,
                        p.mots_surs,
                        p.mots_inexpliques.len(),
                        p.mots_inexpliques.iter().take(12).collect::<Vec<_>>(),
                        p.raisons_de_structure,
                        if p.raison.is_some() || !p.raisons_de_structure.is_empty() { "repli image" } else { "comprise" },
                    );
                }
                println!("{chemin} | {duree:.2} s");
            }
        }
    }
}
