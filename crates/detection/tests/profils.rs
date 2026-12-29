//! Essais par l'interface publique : références, profils, catégories cochées, termes de l'utilisateur,
//! numéro « à vérifier » (défaut M2) et retrait partiel (défaut M3).
//! Toutes les valeurs sont inventées.

use detection::{appliquer_termes, detecter_regles, filtrer_categories, Detecteur, ModeleNer, OptionsDetection, DETAIL_NIR_A_VERIFIER, DETAIL_TERME_UTILISATEUR};
use noyau::{Categorie, ChoixCategories, Detection, GenreZone, IdZone, Profil, Resultat, Source, TermesUtilisateur, Zone};

fn z() -> IdZone {
    IdZone::from("z")
}

fn regles(t: &str) -> Vec<Detection> {
    detecter_regles(&z(), t, &OptionsDetection::default())
}

fn vus(v: &[Detection]) -> Vec<(Categorie, &str)> {
    v.iter().map(|d| (d.categorie, d.valeur.as_str())).collect()
}

fn de(v: &[Detection], c: Categorie) -> Vec<&str> {
    v.iter().filter(|d| d.categorie == c).map(|d| d.valeur.as_str()).collect()
}

fn detecteur(profil: Profil) -> Detecteur {
    Detecteur::regles_seules(OptionsDetection::pour_profil(profil))
}

fn termes(c: &[&str], g: &[&str]) -> TermesUtilisateur {
    TermesUtilisateur { a_caviarder: c.iter().map(|s| s.to_string()).collect(), a_garder: g.iter().map(|s| s.to_string()).collect() }
}

/// Faux modèle : rend les valeurs données, là où elles sont dans le texte.
struct FauxModele(Vec<(&'static str, Categorie, f32)>);

impl ModeleNer for FauxModele {
    fn nom(&self) -> &str {
        "faux"
    }
    fn detecter(&self, zone: &IdZone, texte: &str) -> Resultat<Vec<Detection>> {
        let mut out = Vec::new();
        for (v, c, score) in &self.0 {
            for (i, _) in texte.match_indices(v) {
                out.push(Detection::nouvelle(zone, texte, i, i + v.len(), *c, Source::Modele, *score, "faux")?);
            }
        }
        Ok(out)
    }
}

// ------------------------------------------------------------------ références

#[test]
fn references_cas_valides() {
    for (t, attendu) in [
        ("Facture n° FA-2026-0042 du 3 mars.", "FA-2026-0042"),
        ("AVOIR N° AV-2026-003", "AV-2026-003"),
        ("Devis numéro D2026/118", "D2026/118"),
        ("Bon de commande n° BC-45871", "BC-45871"),
        ("La commande 45871236 est partie hier.", "45871236"),
        ("Dossier : 2026-0314-77", "2026-0314-77"),
        ("Contrat n° 83204175900028 signé", "83204175900028"),
        ("N° client : C-00412", "C-00412"),
        ("Référence à rappeler : 2027110400387", "2027110400387"),
        ("Réf. AB/2026/17", "AB/2026/17"),
        ("N° de suivi : 6A12345678901", "6A12345678901"),
        ("Police n° 778-A-2231", "778-A-2231"),
        ("Sinistre n° 2026-DDE-004518, survenu hier", "2026-DDE-004518"),
        ("Numéro d'adhérent : 0045123", "0045123"),
        ("N° allocataire 1234567", "1234567"),
    ] {
        let d = regles(t);
        assert_eq!(vus(&d), vec![(Categorie::Reference, attendu)], "{t}");
        assert_eq!(d[0].source, Source::RegleContexte, "{t}");
        assert_eq!(&t[d[0].debut..d[0].fin], attendu);
    }
    // le libellé « matricule » garde la catégorie MATRICULE
    assert_eq!(vus(&regles("Matricule : AB12-3456")), vec![(Categorie::Matricule, "AB12-3456")]);
    assert_eq!(vus(&regles("Matricule n° 004512")), vec![(Categorie::Matricule, "004512")]);
}

#[test]
fn references_cas_invalides() {
    for t in [
        // un mot ordinaire après le libellé
        "Dossier complet remis ce jour.",
        "Dossier suivi par le service.",
        "dossier : en cours",
        "Commande urgente à livrer.",
        // « contrat de travail » sans numéro
        "Le contrat de travail est signé par les deux parties.",
        "Contrat de travail à durée indéterminée",
        // nombre trop court sans marqueur, année seule
        "Le dossier 12 est clos.",
        "le contrat 2026 est signé",
        // verbe « avoir », mot « client » : un marqueur est obligatoire
        "Il doit avoir 150000 points.",
        "Le client 45871236 appelle.",
        // date, montant, pourcentage
        "Facture du 12/03/2026",
        "Facture : 12/03/2026",
        "Total facture : 2 766,00 €",
        "Devis : 18400 euros",
        "Remise : 15 %",
    ] {
        let d = regles(t);
        assert!(de(&d, Categorie::Reference).is_empty(), "{t} : {d:?}");
    }
}

#[test]
fn un_telephone_ou_un_siret_apres_reference_garde_sa_categorie() {
    let t = "Référence : 06 12 34 56 78";
    assert_eq!(vus(&regles(t)), vec![(Categorie::Tel, "06 12 34 56 78")]);
    let t = "Référence n° 0612345678";
    let d = regles(t);
    assert_eq!(vus(&d), vec![(Categorie::Tel, "0612345678")]);
    assert_eq!(d[0].source, Source::Regle);
    // SIRET valide (Luhn), avec et sans espaces
    for t in ["Référence : 402 519 375 00016", "Référence n° 40251937500016", "Dossier n° 402 519 375 00016"] {
        let d = regles(t);
        assert_eq!(d.iter().map(|x| (x.categorie, x.source)).collect::<Vec<_>>(), vec![(Categorie::Siret, Source::Regle)], "{t} : {d:?}");
    }
    // IBAN valide et e-mail
    let d = regles("Référence : FR76 3000 6000 0112 3456 7890 189");
    assert_eq!(d.iter().map(|x| x.categorie).collect::<Vec<_>>(), vec![Categorie::Iban], "{d:?}");
    let d = regles("Référence client : c4512@exemple.fr");
    assert_eq!(d.iter().map(|x| x.categorie).collect::<Vec<_>>(), vec![Categorie::Email], "{d:?}");
    // 14 chiffres à Luhn faux après « contrat » : pas un SIRET, une référence
    let d = regles("Contrat n° 40251937500017");
    assert_eq!(vus(&d), vec![(Categorie::Reference, "40251937500017")]);
}

#[test]
fn la_reference_se_propage_dans_tout_le_document() {
    let zones = vec![
        Zone::lue("meta", GenreZone::Metadonnee, "Facture FA-2026-0042 - prestation de conseil"),
        Zone::lue("corps", GenreZone::Corps, "FACTURE N° FA-2026-0042\nSinistre n° 2026-DDE-004518\nRèglement : rappeler FA 2026 0042 sur le virement."),
        Zone::lue("pied", GenreZone::Pied, "Page 1 — FA-2026-0042 — 2026/DDE/004518 — 2026"),
    ];
    let v = detecteur(Profil::Masquage).detecter_zones(&zones).unwrap();
    let par = |zone: &str| v.iter().filter(|d| d.zone.as_str() == zone).map(|d| (d.categorie, d.valeur.as_str(), d.source)).collect::<Vec<_>>();
    assert_eq!(par("meta"), vec![(Categorie::Reference, "FA-2026-0042", Source::RegleContexte)]);
    assert_eq!(
        par("corps"),
        vec![
            (Categorie::Reference, "FA-2026-0042", Source::RegleContexte),
            (Categorie::Reference, "2026-DDE-004518", Source::RegleContexte),
            (Categorie::Reference, "FA 2026 0042", Source::Propagation),
        ]
    );
    // le pied : les deux références, avec un autre séparateur pour la seconde ; l'année seule reste
    assert_eq!(par("pied"), vec![(Categorie::Reference, "FA-2026-0042", Source::Propagation), (Categorie::Reference, "2026/DDE/004518", Source::Propagation)]);
}

#[test]
fn une_reference_ne_se_propage_pas_dans_un_montant_ni_dans_un_autre_numero() {
    let t = "Commande n° 12345 du mois. Total : 12 345 unités. Lot 912345. Code X-12345-B. Rappel commande 12345.";
    let v = detecteur(Profil::Masquage).detecter_texte(&z(), t).unwrap();
    let positions: Vec<usize> = v.iter().filter(|d| d.categorie == Categorie::Reference).map(|d| d.debut).collect();
    assert_eq!(positions, vec![t.find("12345").unwrap(), t.rfind("12345").unwrap()], "{v:?}");
}

// ------------------------------------------------------------------ profils et catégories

const DOCUMENT: &str =
    "Facture n° FA-2026-0042 du 4 novembre 2026. Mme Jeanne MARTIN, née le 14 mars 1991, tél. 06 12 34 56 78. Total : 1 560,00 € TTC, échéance le 04/12/2026.";

#[test]
fn profil_masquage_par_defaut() {
    let d = Detecteur::regles_seules(OptionsDetection::default());
    assert_eq!(d.options().categories.profil(), Some(Profil::Masquage));
    let v = d.detecter_texte(&z(), DOCUMENT).unwrap();
    assert_eq!(
        vus(&v),
        vec![(Categorie::Reference, "FA-2026-0042"), (Categorie::Nom, "Jeanne MARTIN"), (Categorie::DateNaissance, "14 mars 1991"), (Categorie::Tel, "06 12 34 56 78")]
    );
}

#[test]
fn profil_strict_ajoute_les_dates_et_les_montants() {
    let v = detecteur(Profil::AnonymisationStricte).detecter_texte(&z(), DOCUMENT).unwrap();
    assert_eq!(
        vus(&v),
        vec![
            (Categorie::Reference, "FA-2026-0042"),
            (Categorie::Date, "4 novembre 2026"),
            (Categorie::Nom, "Jeanne MARTIN"),
            (Categorie::DateNaissance, "14 mars 1991"),
            (Categorie::Tel, "06 12 34 56 78"),
            (Categorie::Montant, "1 560,00 €"),
            (Categorie::Date, "04/12/2026"),
        ]
    );
    for w in v.windows(2) {
        assert!(w[0].fin <= w[1].debut, "chevauchement : {w:?}");
    }
    for d in &v {
        assert_eq!(&DOCUMENT[d.debut..d.fin], d.valeur);
    }
}

#[test]
fn chaque_categorie_se_coche_ou_se_decoche() {
    // « Masquage » sans les références
    let mut o = OptionsDetection::pour_profil(Profil::Masquage);
    o.categories.decocher(Categorie::Reference);
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), DOCUMENT).unwrap();
    assert_eq!(vus(&v), vec![(Categorie::Nom, "Jeanne MARTIN"), (Categorie::DateNaissance, "14 mars 1991"), (Categorie::Tel, "06 12 34 56 78")]);
    // « Masquage » avec les montants, sans les téléphones ni les noms
    let mut o = OptionsDetection::pour_profil(Profil::Masquage);
    o.categories.cocher(Categorie::Montant);
    o.categories.decocher(Categorie::Tel);
    o.categories.decocher(Categorie::Nom);
    let mut d = Detecteur::regles_seules(o);
    let v = d.detecter_texte(&z(), DOCUMENT).unwrap();
    assert_eq!(vus(&v), vec![(Categorie::Reference, "FA-2026-0042"), (Categorie::DateNaissance, "14 mars 1991"), (Categorie::Montant, "1 560,00 €")]);
    // le choix se change sans recréer le détecteur
    d.options_mut().categories = ChoixCategories::aucune();
    assert!(d.detecter_texte(&z(), DOCUMENT).unwrap().is_empty());
    // ou pour un seul appel
    let zones = vec![Zone::lue("z", GenreZone::Corps, DOCUMENT)];
    let seul: ChoixCategories = [Categorie::Date].into_iter().collect();
    let r = d.analyser_zones_avec(&zones, &seul, &TermesUtilisateur::default()).unwrap();
    assert_eq!(vus(&r.detections), vec![(Categorie::Date, "4 novembre 2026"), (Categorie::Date, "04/12/2026")]);
}

#[test]
fn une_categorie_decochee_ne_change_pas_la_categorie_des_autres() {
    // Le téléphone est décoché. Le numéro ne doit pas ressortir comme une référence.
    let mut o = OptionsDetection::default();
    o.categories.decocher(Categorie::Tel);
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), "Référence n° 0612345678, dossier n° 2026-0314-77").unwrap();
    assert_eq!(vus(&v), vec![(Categorie::Reference, "2026-0314-77")]);
    // fonction de bas niveau
    let tout = regles("Référence n° 0612345678, dossier n° 2026-0314-77");
    assert_eq!(tout.len(), 2);
    let choix: ChoixCategories = [Categorie::Tel].into_iter().collect();
    assert_eq!(vus(&filtrer_categories(tout, &choix)), vec![(Categorie::Tel, "0612345678")]);
}

#[test]
fn dates_du_profil_strict() {
    let d = detecteur(Profil::AnonymisationStricte);
    let dates = |t: &str| de(&d.detecter_texte(&z(), t).unwrap(), Categorie::Date).into_iter().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(dates("Fait le 12/03/2026, reçu le 2026-03-14 puis le 3 mars 2026."), vec!["12/03/2026", "2026-03-14", "3 mars 2026"]);
    assert_eq!(dates("Livraison le 12/03/26 ou le 1er avril, bilan en mars 2027, relance le 3 janv. 2027."), vec!["12/03/26", "1er avril", "mars 2027", "3 janv. 2027"]);
    assert_eq!(dates("JUGEMENT DU 14 OCTOBRE 2026"), vec!["14 OCTOBRE 2026"]);
    // pas une date
    for t in ["Le mois de mars est froid.", "En 2026, la maison a 12 pièces.", "Version 1.2.26.4 du logiciel", "Le 45/13/2026 n'existe pas.", "Taux de 12,50 %", "Appeler le 01.02.03.04.05"] {
        assert!(dates(t).is_empty(), "{t} : {:?}", dates(t));
    }
    // une date de naissance garde sa catégorie, et sa répétition aussi
    let v = d.detecter_texte(&z(), "Mme Jeanne MARTIN, née le 14 mars 1991. Rappel : 14/03/1991. Signé le 2 mai 2026.").unwrap();
    assert_eq!(de(&v, Categorie::DateNaissance), vec!["14 mars 1991", "14/03/1991"]);
    assert_eq!(de(&v, Categorie::Date), vec!["2 mai 2026"]);
    // une adresse qui porte une date reste une adresse entière
    let v = d.detecter_texte(&z(), "demeurant 12 rue du 8 Mai 1945, 69008 Lyon").unwrap();
    assert_eq!(vus(&v), vec![(Categorie::Adresse, "12 rue du 8 Mai 1945, 69008 Lyon")]);
}

#[test]
fn montants_du_profil_strict() {
    let d = detecteur(Profil::AnonymisationStricte);
    let montants = |t: &str| de(&d.detecter_texte(&z(), t).unwrap(), Categorie::Montant).into_iter().map(str::to_string).collect::<Vec<_>>();
    assert_eq!(montants("Total HT 2 305,00 € ; TVA 461,00 € ; frais 95,00€."), vec!["2 305,00 €", "461,00 €", "95,00€"]);
    assert_eq!(montants("la somme de 38 400 euros, puis 40 euros et 42,50 euros"), vec!["38 400 euros", "40 euros", "42,50 euros"]);
    assert_eq!(montants("Budget : 12 k€, soit 1.560,00 EUR ; plafond de 3 millions d'euros ; € 1 200 d'avance."), vec!["12 k€", "1.560,00 EUR", "3 millions d'euros", "€ 1 200"]);
    // colonne de facture sans monnaie : nombre à 2 décimales
    assert_eq!(montants("Audit\n2 jours\n780,00\n1 560,00"), vec!["780,00", "1 560,00"]);
    // pas un montant
    for t in ["TVA 20 %", "Taux de 12,50 %", "Hauteur 3,50 m", "151,67h travaillées", "le 4 novembre 2026", "44000 Nantes", "article 700 du code"] {
        assert!(montants(t).is_empty(), "{t} : {:?}", montants(t));
    }
    // en « Masquage », aucun montant ni aucune date
    let v = detecteur(Profil::Masquage).detecter_texte(&z(), "Total : 2 305,00 € le 4 novembre 2026").unwrap();
    assert!(v.is_empty(), "{v:?}");
}

// ------------------------------------------------------------------ termes de l'utilisateur

#[test]
fn terme_a_caviarder() {
    let t = "Le projet ALBATROS avance. Voir Projet  Albatros et les albatrosses. M. Jean Dupont suit le projet albatros.";
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_caviarder("Projet Albatros");
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), t).unwrap();
    let manuelles: Vec<&Detection> = v.iter().filter(|d| d.source == Source::Manuelle).collect();
    assert_eq!(manuelles.iter().map(|d| d.valeur.as_str()).collect::<Vec<_>>(), vec!["projet ALBATROS", "Projet  Albatros", "projet albatros"]);
    assert!(manuelles.iter().all(|d| d.categorie == Categorie::Autre && d.score == 1.0 && d.detail == DETAIL_TERME_UTILISATEUR));
    assert_eq!(de(&v, Categorie::Nom), vec!["Jean Dupont"]);
    // même quand toutes les catégories sont décochées
    let mut o = OptionsDetection::default();
    o.categories = ChoixCategories::aucune();
    o.termes.ajouter_a_caviarder("albatros");
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), t).unwrap();
    assert_eq!(v.len(), 3);
    assert!(v.iter().all(|d| d.source == Source::Manuelle));
}

#[test]
fn terme_a_caviarder_dans_une_detection() {
    // Le terme coupe la détection : chaque occurrence est une détection manuelle, et rien ne redevient lisible.
    let t = "M. Jean Dupont habite ici. Dupont a signé.";
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_caviarder("dupont");
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), t).unwrap();
    assert_eq!(
        v.iter().map(|d| (d.valeur.as_str(), d.categorie, d.source)).collect::<Vec<_>>(),
        vec![("Jean", Categorie::Nom, Source::RegleContexte), ("Dupont", Categorie::Autre, Source::Manuelle), ("Dupont", Categorie::Autre, Source::Manuelle)]
    );
    for w in v.windows(2) {
        assert!(w[0].fin <= w[1].debut);
    }
}

#[test]
fn terme_a_garder_gagne_sur_le_modele_le_contexte_et_la_propagation() {
    let t = "La chaudière Saunier Duval est en panne. M. Paul Hermelin, dossier n° 2026-0314-77. Hermelin a rappelé. Duval aussi.";
    let modele = || Box::new(FauxModele(vec![("Saunier Duval", Categorie::Nom, 0.95)]));
    // sans la liste : la marque est prise pour un nom, et « Duval » est propagé
    let v = Detecteur::avec_modele(modele(), OptionsDetection::default()).detecter_texte(&z(), t).unwrap();
    assert_eq!(de(&v, Categorie::Nom), vec!["Saunier Duval", "Paul Hermelin", "Hermelin", "Duval"]);
    // avec la liste : la marque reste, et elle ne sert plus de graine à la propagation
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_garder("Saunier Duval");
    let v = Detecteur::avec_modele(modele(), o).detecter_texte(&z(), t).unwrap();
    assert_eq!(vus(&v), vec![(Categorie::Nom, "Paul Hermelin"), (Categorie::Reference, "2026-0314-77"), (Categorie::Nom, "Hermelin")]);
    // règle de contexte (nom après civilité, référence) et propagation : le terme gagne aussi
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_garder("hermelin");
    o.termes.ajouter_a_garder("2026-0314-77");
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), t).unwrap();
    assert_eq!(vus(&v), vec![(Categorie::Nom, "Paul")]);
}

#[test]
fn terme_a_garder_et_regle_validee() {
    let t = "Standard : 01 23 45 67 89. Écrire à martin@exemple.fr. M. Martin répond. IBAN FR76 3000 6000 0112 3456 7890 189.";
    let sans = Detecteur::regles_seules(OptionsDetection::default()).detecter_texte(&z(), t).unwrap();
    assert_eq!(sans.iter().map(|d| d.categorie).collect::<Vec<_>>(), vec![Categorie::Tel, Categorie::Email, Categorie::Nom, Categorie::Iban]);
    // « Martin » est dans l'e-mail par hasard : l'e-mail (règle validée) reste caviardé en entier
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_garder("Martin");
    o.termes.ajouter_a_garder("3000 6000");
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), t).unwrap();
    assert_eq!(v.iter().map(|d| d.categorie).collect::<Vec<_>>(), vec![Categorie::Tel, Categorie::Email, Categorie::Iban]);
    assert_eq!(de(&v, Categorie::Email), vec!["martin@exemple.fr"]);
    // la valeur écrite telle quelle par l'utilisateur (aux espaces et à la casse près) : elle reste lisible
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_garder("0123456789");
    o.termes.ajouter_a_garder("MARTIN@EXEMPLE.FR");
    let v = Detecteur::regles_seules(o).detecter_texte(&z(), t).unwrap();
    assert_eq!(v.iter().map(|d| d.categorie).collect::<Vec<_>>(), vec![Categorie::Nom, Categorie::Iban]);
}

#[test]
fn a_caviarder_gagne_sur_a_garder() {
    let t = "Projet Albatros.";
    let v = appliquer_termes(&z(), t, vec![], &termes(&["Albatros"], &["Albatros"]));
    assert_eq!(v.iter().map(|d| (d.valeur.as_str(), d.source)).collect::<Vec<_>>(), vec![("Albatros", Source::Manuelle)]);
}

// ------------------------------------------------------------------ défauts M2 et M3

#[test]
fn m2_nir_a_cle_fausse_apres_son_libelle() {
    let t = "Formulaire : le numéro de sécurité sociale a 15 chiffres, exemple de saisie 1 59 01 75 112 033 21.";
    // texte natif : pas caviardé, signalé « à vérifier »
    let natif = vec![Zone::lue("corps", GenreZone::Corps, t)];
    let r = detecteur(Profil::Masquage).analyser_zones(&natif).unwrap();
    assert!(r.detections.is_empty(), "{:?}", r.detections);
    assert_eq!(r.a_verifier.iter().map(|d| (d.categorie, d.valeur.as_str(), d.detail.as_str())).collect::<Vec<_>>(), vec![(Categorie::Nir, "1 59 01 75 112 033 21", DETAIL_NIR_A_VERIFIER)]);
    assert!(detecteur(Profil::Masquage).detecter_zones(&natif).unwrap().is_empty());
    // texte lu par l'OCR : caviardé, car une erreur de lecture casse la clé
    let ocr = vec![Zone::lue("scan", GenreZone::Scan, t).avec_ocr(Some(90.0))];
    let r = detecteur(Profil::Masquage).analyser_zones(&ocr).unwrap();
    assert_eq!(vus(&r.detections), vec![(Categorie::Nir, "1 59 01 75 112 033 21")]);
    assert!(r.a_verifier.is_empty());
    // catégorie NIR décochée : rien à vérifier
    let mut o = OptionsDetection::default();
    o.categories.decocher(Categorie::Nir);
    assert!(Detecteur::regles_seules(o).analyser_zones(&natif).unwrap().a_verifier.is_empty());
    // l'utilisateur garde le numéro : rien à vérifier
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_garder("1 59 01 75 112 033 21");
    assert!(Detecteur::regles_seules(o).analyser_zones(&natif).unwrap().a_verifier.is_empty());
    // l'utilisateur l'ajoute à la main : caviardé, plus rien à vérifier
    let mut o = OptionsDetection::default();
    o.termes.ajouter_a_caviarder("159017511203321");
    let r = Detecteur::regles_seules(o).analyser_zones(&natif).unwrap();
    assert_eq!(r.detections.iter().map(|d| (d.valeur.as_str(), d.source)).collect::<Vec<_>>(), vec![("1 59 01 75 112 033 21", Source::Manuelle)]);
    assert!(r.a_verifier.is_empty());
}

#[test]
fn m3_le_nom_complet_est_pris() {
    // le modèle propose le nom entier : le dernier mot, un mot commun avec une majuscule, reste dans le nom
    let t = "La fuite vient de l'appartement occupé par NGUYEN Thi Mai. Reçu en mai.";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("NGUYEN Thi Mai", Categorie::Nom, 0.99)])), OptionsDetection::default());
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Nom, "NGUYEN Thi Mai")]);
    // un mot commun détaché du nom par une ponctuation, ou suivi de « : », est toujours retiré
    let t = "Greffier lors des débats : M. Kévin LEMOINE. Greffier présent.";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Kévin LEMOINE. Greffier", Categorie::Nom, 0.9)])), OptionsDetection { propagation: false, ..OptionsDetection::default() });
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Nom, "Kévin LEMOINE")]);
    let t = "Nom : Hermelin Prénom : Paul";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Hermelin Prénom", Categorie::Nom, 0.9)])), OptionsDetection { propagation: false, ..OptionsDetection::default() });
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Nom, "Hermelin")]);
    // un mot commun en minuscules à la fin est retiré
    let t = "Reçu par Jeanne Hermelin et son conseil.";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Jeanne Hermelin et", Categorie::Nom, 0.9)])), OptionsDetection::default());
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Nom, "Jeanne Hermelin")]);
}

#[test]
fn m3_le_mot_entier_est_pris() {
    // le modèle coupe un mot ou un nom composé : la détection est étendue au mot entier
    let t = "Reçu par Amandine Roche-Lambert hier, avec Kerouédan.";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Amandine Roche", Categorie::Nom, 0.9), ("Kerou", Categorie::Nom, 0.9)])), OptionsDetection::default());
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Nom, "Amandine Roche-Lambert"), (Categorie::Nom, "Kerouédan")]);
}

#[test]
fn m3_la_societe_complete_est_prise() {
    let o = || OptionsDetection { propagation: false, ..OptionsDetection::default() };
    // le modèle ne propose que la fin du nom
    let t = "Assurances Maritimes du Ponant — agence de Brest";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Ponant", Categorie::Societe, 0.61)])), o());
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Societe, "Assurances Maritimes du Ponant")]);
    let t = "Employeur\nBoulangerie Les Trois Épis SARL M. Paul HERMELIN";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Les Trois Épis SARL", Categorie::Societe, 0.9)])), o());
    assert_eq!(vus(&d.detecter_texte(&z(), t).unwrap()), vec![(Categorie::Societe, "Boulangerie Les Trois Épis SARL"), (Categorie::Nom, "Paul HERMELIN")]);
    // pas d'extension : mot en minuscules, ponctuation, mot commun, autre détection
    for (t, societe, attendu) in [
        ("Il travaille pour la société Durand Logistique.", "Durand Logistique", "Durand Logistique"),
        ("Entreprise : Plomberie Garrigue", "Plomberie Garrigue", "Plomberie Garrigue"),
        ("Le directeur du Ponant a signé.", "Ponant", "Ponant"),
        ("Facture Durand Logistique", "Durand Logistique", "Durand Logistique"),
        ("Reçu par Jeanne Hermelin Durand Logistique", "Durand Logistique", "Durand Logistique"),
    ] {
        let d = Detecteur::avec_modele(Box::new(FauxModele(vec![(societe, Categorie::Societe, 0.9), ("Jeanne Hermelin", Categorie::Nom, 0.95)])), o());
        let v = d.detecter_texte(&z(), t).unwrap();
        assert_eq!(de(&v, Categorie::Societe), vec![attendu], "{t}");
    }
    // une élision dans le nom
    let t = "La Caisse d'Épargne du Ponant est citée.";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Ponant", Categorie::Societe, 0.9)])), o());
    assert_eq!(de(&d.detecter_texte(&z(), t).unwrap(), Categorie::Societe), vec!["Caisse d'Épargne du Ponant"]);
    // l'extension ne fabrique pas une institution
    let t = "La Mairie du Ponant est citée.";
    let d = Detecteur::avec_modele(Box::new(FauxModele(vec![("Ponant", Categorie::Societe, 0.9)])), o());
    assert_eq!(de(&d.detecter_texte(&z(), t).unwrap(), Categorie::Societe), vec!["Ponant"]);
}
