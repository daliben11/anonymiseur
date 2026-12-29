//! Essais des règles par l'interface publique : cas valides et cas à ne pas prendre.
//! Toutes les valeurs sont inventées. Les clés sont calculées pour l'essai.

use detection::{analyser_regles, detecter_regles, fusionner, OptionsDetection, DETAIL_NIR_A_VERIFIER, DETAIL_NIR_SUITE_A_VERIFIER};
use noyau::{Categorie, Detection, IdZone, Source};

fn det(t: &str) -> Vec<Detection> {
    detecter_regles(&IdZone::from("z"), t, &OptionsDetection::default())
}

fn valeurs(t: &str, c: Categorie) -> Vec<String> {
    det(t).into_iter().filter(|d| d.categorie == c).map(|d| d.valeur).collect()
}

fn valides(t: &str, c: Categorie) -> Vec<String> {
    det(t).into_iter().filter(|d| d.categorie == c && d.source == Source::Regle).map(|d| d.valeur).collect()
}

#[test]
fn nir_dans_un_texte() {
    assert_eq!(valides("NIR 2 76 05 33 063 118 50, demeurant", Categorie::Nir), vec!["2 76 05 33 063 118 50"]);
    assert_eq!(valides("n° 276053306311850.", Categorie::Nir), vec!["276053306311850"]);
    assert_eq!(valides("NIR : 1 74 03 2A 004 088 16", Categorie::Nir), vec!["1 74 03 2A 004 088 16"]);
    // clé fausse, sans libellé : ce n'est pas un NIR
    assert!(valeurs("référence 2 76 05 33 063 118 51 du lot", Categorie::Nir).is_empty());
    // collé à un autre chiffre
    assert!(valeurs("code 9276053306311850", Categorie::Nir).is_empty());
}

#[test]
fn nir_libelle_et_cle_fausse_ou_ocr() {
    let z = IdZone::from("z");
    let o = OptionsDetection::default();
    // Texte lu par l'OCR : une erreur de lecture casse la clé. Le numéro est caviardé.
    let d = analyser_regles(&z, "N° de sécurité sociale : 2 76 05 33 063 118 51", true, &o);
    assert_eq!(d.detections.len(), 1);
    assert!(d.a_verifier.is_empty());
    let x = &d.detections[0];
    assert_eq!((x.categorie, x.source, x.valeur.as_str()), (Categorie::Nir, Source::RegleContexte, "2 76 05 33 063 118 51"));
    // un chiffre perdu par l'OCR : la suite de chiffres après le libellé est prise en entier
    let d = analyser_regles(&z, "N° de sécurité sociale : 2 76 05 33 06 118 50", true, &o);
    assert_eq!(d.detections.len(), 1, "{d:?}");
    assert_eq!(d.detections[0].valeur, "2 76 05 33 06 118 50");
}

/// Défaut M2 : dans un texte natif, un NIR à clé fausse n'est pas caviardé parce qu'il suit son libellé.
/// Il est rendu « à vérifier ».
#[test]
fn nir_libelle_et_cle_fausse_dans_un_texte_natif() {
    let z = IdZone::from("z");
    let o = OptionsDetection::default();
    let t = "Formulaire : le numéro de sécurité sociale a 15 chiffres, exemple de saisie 1 59 01 75 112 033 21.";
    assert!(det(t).is_empty(), "{:?}", det(t));
    let r = analyser_regles(&z, t, false, &o);
    assert!(r.detections.is_empty());
    assert_eq!(r.a_verifier.len(), 1);
    let v = &r.a_verifier[0];
    assert_eq!((v.categorie, v.valeur.as_str(), v.detail.as_str()), (Categorie::Nir, "1 59 01 75 112 033 21", DETAIL_NIR_A_VERIFIER));
    assert_eq!(&t[v.debut..v.fin], v.valeur);
    // suite de chiffres qui n'a pas la forme d'un NIR
    let r = analyser_regles(&z, "N° de sécurité sociale : 2 76 05 33 06 118 50", false, &o);
    assert!(r.detections.is_empty());
    assert_eq!(r.a_verifier.len(), 1);
    assert_eq!(r.a_verifier[0].detail, DETAIL_NIR_SUITE_A_VERIFIER);
    // la clé juste reste une détection validée, avec ou sans libellé ; rien à vérifier
    let r = analyser_regles(&z, "N° de sécurité sociale : 2 76 05 33 063 118 50", false, &o);
    assert_eq!(r.detections.len(), 1);
    assert_eq!(r.detections[0].source, Source::Regle);
    assert!(r.a_verifier.is_empty());
    // sans les règles de contexte : rien à vérifier non plus
    let cles = OptionsDetection { regles_de_contexte: false, ..OptionsDetection::default() };
    assert!(analyser_regles(&z, t, false, &cles).a_verifier.is_empty());
}

#[test]
fn siren_siret_dans_un_texte() {
    let t = "immatriculée sous le numéro SIREN 402 519 375, SIRET 402 519 375 00016, dont le siège";
    assert_eq!(valides(t, Categorie::Siren), vec!["402 519 375"]);
    assert_eq!(valides(t, Categorie::Siret), vec!["402 519 375 00016"]);
    // 9 chiffres valides, sans libellé et sans écriture 3-3-3
    assert!(valeurs("commande 402519375 expédiée", Categorie::Siren).is_empty());
    // écriture 3-3-3, Luhn faux
    assert!(valeurs("lot 402 519 376 reçu", Categorie::Siren).is_empty());
    // 13 chiffres après un libellé : ce n'est ni un SIREN ni un SIRET. C'est une référence.
    for t in ["Référence contrat : 2027041500421 Entre", "FACTURE N° 2027110400387"] {
        let d = det(t);
        assert_eq!(d.iter().map(|x| x.categorie).collect::<Vec<_>>(), vec![Categorie::Reference], "{t}");
    }
    // libellé et Luhn faux : pris par la règle de contexte
    let d = det("SIRET : 402 519 375 00017");
    assert_eq!((d[0].categorie, d[0].source), (Categorie::Siret, Source::RegleContexte));
}

#[test]
fn siret_de_la_poste_dans_un_texte() {
    assert_eq!(valides("La Poste, SIRET 356 000 000 10000.", Categorie::Siret), vec!["356 000 000 10000"]);
    // même forme, autre SIREN, Luhn faux, sans libellé
    assert!(valeurs("lot 356 000 001 10000 reçu", Categorie::Siret).is_empty());
}

#[test]
fn tva_fr() {
    assert_eq!(valides("TVA FR93402519375", Categorie::Tva), vec!["FR93402519375"]);
    assert_eq!(valides("N° TVA intracommunautaire : FR93 402519375", Categorie::Tva), vec!["FR93 402519375"]);
    assert_eq!(valides("n° FR93 4025 1937 5.", Categorie::Tva), vec!["FR93 4025 1937 5"]);
    assert!(valeurs("code FR94402519375", Categorie::Tva).is_empty());
}

#[test]
fn iban() {
    let t = "IBAN : FR16 3000 4008 1900 0123 4567 892\nRéférence";
    let d = det(t);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!((d[0].categorie, d[0].source, d[0].valeur.as_str()), (Categorie::Iban, Source::Regle, "FR16 3000 4008 1900 0123 4567 892"));
    assert_eq!(valides("virement sur DE44 5001 0517 5407 3249 31.", Categorie::Iban), vec!["DE44 5001 0517 5407 3249 31"]);
    assert_eq!(valides("compte NL91ABNA0417164300 ou BE62 5100 0754 7061", Categorie::Iban), vec!["NL91ABNA0417164300", "BE62 5100 0754 7061"]);
    // clé fausse, sans libellé
    assert!(valeurs("code FR16 3000 4008 1900 0123 4567 893", Categorie::Iban).is_empty());
    // clé fausse, avec libellé
    let d = det("IBAN : FR16 3000 4008 1900 0123 4567 893");
    assert_eq!((d[0].categorie, d[0].source), (Categorie::Iban, Source::RegleContexte));
}

#[test]
fn telephone() {
    for (t, v) in [
        ("tél. 04 12 34 56 78,", "04 12 34 56 78"),
        ("au 0612345678.", "0612345678"),
        ("au 06.12.34.56.78 ou", "06.12.34.56.78"),
        ("au 06-12-34-56-78 ou", "06-12-34-56-78"),
        ("joindre au +33 5 12 34 56 78 ou", "+33 5 12 34 56 78"),
        ("(+33612345678)", "+33612345678"),
        ("tel 0033 6 12 34 56 78", "0033 6 12 34 56 78"),
        ("tel +33 (0)6 12 34 56 78", "+33 (0)6 12 34 56 78"),
    ] {
        assert_eq!(valeurs(t, Categorie::Tel), vec![v], "{t}");
    }
    for t in ["réf 2027041500421", "le 12/03/2021", "montant 06 12 34 56", "code 00 12 34 56 78", "n° 106123456780", "1 870 63 15 55"] {
        assert!(valeurs(t, Categorie::Tel).is_empty(), "{t}");
    }
}

#[test]
fn email() {
    assert_eq!(valeurs("courriel jeanne.martin@messagerie-exemple.fr, ci-après", Categorie::Email), vec!["jeanne.martin@messagerie-exemple.fr"]);
    assert_eq!(valeurs("mailto:dr.durand+rdv@cabinet.exemple.co.uk.", Categorie::Email), vec!["dr.durand+rdv@cabinet.exemple.co.uk"]);
    assert!(valeurs("prix @ 12 euros, a@b", Categorie::Email).is_empty());
}

#[test]
fn plaque_siv() {
    assert_eq!(valeurs("immatriculé AB-123-CD, représentée", Categorie::Plaque), vec!["AB-123-CD"]);
    assert_eq!(valeurs("immatriculé AB 123 CD, a percuté", Categorie::Plaque), vec!["AB 123 CD"]);
    assert_eq!(valeurs("véhicule AB 123\nCD était", Categorie::Plaque), vec!["AB 123\nCD"]);
    assert_eq!(valeurs("plaque AB123CD.", Categorie::Plaque), vec!["AB123CD"]);
    for t in ["AI-123-BC", "AO-123-BC", "SS-123-AB", "AB-123-SS", "AB-1234-CD", "ab-123-cd", "XAB-123-CD"] {
        assert!(valeurs(t, Categorie::Plaque).is_empty(), "{t}");
    }
}

#[test]
fn rpps() {
    assert_eq!(valides("n° RPPS 10104578231, cabinet", Categorie::Rpps), vec!["10104578231"]);
    // Luhn faux, sans libellé
    assert!(valeurs("dossier 10104578232", Categorie::Rpps).is_empty());
    // Luhn juste, sans libellé, sans le préfixe 10
    assert!(valeurs("dossier 81004578233", Categorie::Rpps).is_empty());
    let d = det("RPPS : 10104578232");
    assert_eq!((d[0].categorie, d[0].source), (Categorie::Rpps, Source::RegleContexte));
}

#[test]
fn code_postal_ville() {
    assert_eq!(valeurs("situé à 69008 Lyon, représentée", Categorie::Adresse), vec!["69008 Lyon"]);
    assert_eq!(valeurs("93200 Saint-Denis.", Categorie::Adresse), vec!["93200 Saint-Denis"]);
    assert_eq!(valeurs("76600 Le Havre\nFrance", Categorie::Adresse), vec!["76600 Le Havre"]);
    assert_eq!(valeurs("13100 Aix-en-Provence", Categorie::Adresse), vec!["13100 Aix-en-Provence"]);
    assert_eq!(valeurs("62200 Boulogne sur Mer", Categorie::Adresse), vec!["62200 Boulogne sur Mer"]);
    assert_eq!(valeurs("33000 Bordeaux M. Paul", Categorie::Adresse), vec!["33000 Bordeaux"]);
    assert!(det("le site de Saint-Denis pour les besoins").is_empty());
    for t in ["total 12345 Euros", "00123 Ville", "99999 Ville", "36 000 euros", "réf 123456 Paris", "AB-20418 Lettre"] {
        assert!(valeurs(t, Categorie::Adresse).is_empty(), "{t}");
    }
}

#[test]
fn date_de_naissance_en_contexte() {
    assert_eq!(valeurs("Mme X, née le 9 avril 1990 à Nantes", Categorie::DateNaissance), vec!["9 avril 1990"]);
    assert_eq!(valeurs("Date de naissance\n05/12/1983\nN°", Categorie::DateNaissance), vec!["05/12/1983"]);
    assert_eq!(valeurs("né le 1er février 1968", Categorie::DateNaissance), vec!["1er février 1968"]);
    assert_eq!(valeurs("date de naissance : 1983-12-05", Categorie::DateNaissance), vec!["1983-12-05"]);
    assert_eq!(valeurs("né(e) le 07.02.1968", Categorie::DateNaissance), vec!["07.02.1968"]);
    assert!(det("Fait à Lyon, le 18 novembre 2026.").is_empty());
    assert!(det("engagée à compter du 5 janvier 2027").is_empty());
    // un chiffre sépare le mot « née » de la seconde date
    assert_eq!(valeurs("née le 05/12/1983, reçue le 03/09/2026", Categorie::DateNaissance), vec!["05/12/1983"]);
    assert!(det("né le 32/13/1984").is_empty());
}

#[test]
fn nom_apres_civilite() {
    for (t, v) in [
        ("représentée par M. Paul DURAND-LEROY, en qualité", "Paul DURAND-LEROY"),
        ("Mme Jeanne MARTIN, née", "Jeanne MARTIN"),
        ("au profit de Me\nDurand ;", "Durand"),
        ("adressé au Dr Martin.\nPersonne", "Martin"),
        ("Greffier : M. Paul\nDURAND.", "Paul\nDURAND"),
        ("Mme Jeanne MARTIN-PETIT\nDate de naissance", "Jeanne MARTIN-PETIT"),
        ("Monsieur Durand, Nous accusons", "Durand"),
        ("Mme MARTIN-PETIT et la société", "MARTIN-PETIT"),
        ("Mme Chloé N'Guyen-Duval reçoit", "Chloé N'Guyen-Duval"),
    ] {
        assert_eq!(valeurs(t, Categorie::Nom), vec![v], "{t}");
    }
    for t in ["Madame, Monsieur,", "Monsieur le Président", "le Dr de garde", "Mme la Directrice", "Me voici"] {
        assert!(valeurs(t, Categorie::Nom).is_empty(), "{t}");
    }
}

#[test]
fn adresse_numero_voie() {
    for (t, v) in [
        ("demeurant 8 impasse des Lilas, 69003 Lyon,", "8 impasse des Lilas"),
        ("demeurant 41\nboulevard des Pins-Verts, 93100", "41\nboulevard des Pins-Verts"),
        ("22 rue du Four-à-Chaux 33800 Bordeaux", "22 rue du Four-à-Chaux"),
        ("30 rue de la Mare-aux-Canards, 75011 Paris", "30 rue de la Mare-aux-Canards"),
        ("15 rue des Meuniers 11 chemin des Vignes", "15 rue des Meuniers"),
        ("au 12 bis avenue de l'Europe.", "12 bis avenue de l'Europe"),
        ("3 allée des Roses-Rouges\n35000 Rennes", "3 allée des Roses-Rouges"),
    ] {
        assert_eq!(valeurs(t, Categorie::Adresse).first().map(|s| s.as_str()), Some(v), "{t}");
    }
    for t in ["à l'intersection de l'avenue de la Gare et de la rue du Port", "pendant 2 jours", "article 700 du code", "2 cours de soutien"] {
        assert!(valeurs(t, Categorie::Adresse).is_empty(), "{t}");
    }
}

#[test]
fn adresse_avec_une_date_dans_le_nom_de_la_voie() {
    assert_eq!(valeurs("demeurant 12 rue du 8 Mai 1945 à Lyon", Categorie::Adresse), vec!["12 rue du 8 Mai 1945"]);
    assert_eq!(valeurs("au 3 place du 11 Novembre, près de la gare", Categorie::Adresse), vec!["3 place du 11 Novembre"]);
    // un nombre après la voie ne la prolonge pas
    assert_eq!(valeurs("au 15 rue des Minotiers 11 chemin des Vignes", Categorie::Adresse), vec!["15 rue des Minotiers", "11 chemin des Vignes"]);
    assert_eq!(valeurs("au 12 rue Victor Hugo 2026 fois", Categorie::Adresse), vec!["12 rue Victor Hugo"]);
    assert_eq!(valeurs("au 12 rue des Lilas 2 étage", Categorie::Adresse), vec!["12 rue des Lilas"]);
}

#[test]
fn matricule() {
    assert_eq!(valeurs("éducation — matricule AB-20418 Lettre", Categorie::Matricule), vec!["AB-20418"]);
    assert_eq!(valeurs("Matricule : XY-0042\n", Categorie::Matricule), vec!["XY-0042"]);
    assert!(valeurs("véhicule immatriculé AB-123-CD", Categorie::Matricule).is_empty());
}

#[test]
fn sans_les_regles_de_contexte() {
    let t = "M. Jean DUPONT, né le 9 avril 1990, 8 impasse des Lilas, 69003 Lyon, matricule AB-20418, tél. 06 12 34 56 78, NIR : 2 76 05 33 063 118 51";
    let o = OptionsDetection { regles_de_contexte: false, ..OptionsDetection::default() };
    let d = detecter_regles(&IdZone::from("z"), t, &o);
    let v: Vec<&str> = d.iter().map(|x| x.valeur.as_str()).collect();
    assert_eq!(v, vec!["69003 Lyon", "06 12 34 56 78"]);
    assert!(d.iter().all(|x| x.source == Source::Regle));
}

#[test]
fn positions_en_octets_et_sans_chevauchement() {
    let t = "Société Éclair — SIRET 402 519 375 00016 — tél. 04 12 34 56 78 — IBAN FR16 3000 4008 1900 0123 4567 892";
    let d = det(t);
    for x in &d {
        assert_eq!(&t[x.debut..x.fin], x.valeur);
        assert_eq!(x.zone, IdZone::from("z"));
    }
    for w in d.windows(2) {
        assert!(w[0].fin <= w[1].debut, "chevauchement : {w:?}");
    }
    assert_eq!(d.iter().map(|x| x.categorie).collect::<Vec<_>>(), vec![Categorie::Siret, Categorie::Tel, Categorie::Iban]);
}

#[test]
fn un_identifiant_a_cle_fausse_n_est_pas_pris() {
    // 14 chiffres sans Luhn après « numéro de commande » : pas un SIRET, mais une référence
    let d = det("Le numéro de commande 73829 46150 0027 figure sur le bon.");
    assert_eq!(d.iter().map(|x| (x.categorie, x.valeur.as_str())).collect::<Vec<_>>(), vec![(Categorie::Reference, "73829 46150 0027")]);
    // 9 chiffres sans Luhn, IBAN et NIR à clé fausse, sans libellé
    for t in [
        "L'article 123456789 du catalogue est en rupture.",
        "Le code de suivi du colis est FR16 3000 4008 1900 0123 4567 899.",
        "Le ticket 1 59 08 75 056 204 69 reste ouvert.",
    ] {
        let d = det(t);
        assert!(d.is_empty(), "{t} : {d:?}");
    }
}

#[test]
fn fusion_sans_modele_colle_l_adresse() {
    let t = "M. Paul DURAND, 8 impasse des Lilas, 69003 Lyon.";
    let o = OptionsDetection::default();
    let z = IdZone::from("z");
    let v = fusionner(&z, t, detecter_regles(&z, t, &o), vec![], &o);
    let vus: Vec<&str> = v.iter().map(|x| x.valeur.as_str()).collect();
    assert_eq!(vus, vec!["Paul DURAND", "8 impasse des Lilas, 69003 Lyon"]);
}
