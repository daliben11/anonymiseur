#!/usr/bin/env python3
"""Génère communes.txt, villes.txt et regions_departements.txt depuis le Code officiel géographique (COG) de l'Insee.

Usage : python3 generer_cog.py DOSSIER_COG [DOSSIER_SORTIE]

DOSSIER_COG contient les fichiers CSV du millésime, téléchargés depuis
https://www.data.gouv.fr/datasets/code-officiel-geographique-1 (Insee, Licence Ouverte 2.0) :
  v_commune_AAAA.csv, v_commune_comer_AAAA.csv, v_departement_AAAA.csv, v_region_AAAA.csv, v_arrondissement_AAAA.csv

Ce script ne télécharge rien. Il n'écrit que les 3 fichiers de sortie.
"""
import csv
import glob
import sys
from pathlib import Path


def lire(dossier, motif):
    fichiers = sorted(glob.glob(str(Path(dossier) / motif)))
    if not fichiers:
        sys.exit(f"fichier absent : {motif}")
    with open(fichiers[-1], encoding="utf-8", newline="") as f:
        return Path(fichiers[-1]).name, list(csv.DictReader(f))


def ecrire(chemin, entete, noms):
    with open(chemin, "w", encoding="utf-8") as f:
        for ligne in entete:
            f.write(f"# {ligne}\n")
        for n in noms:
            f.write(n + "\n")
    print(f"{chemin} : {len(noms)} lignes")


def main():
    cog = sys.argv[1]
    sortie = Path(sys.argv[2] if len(sys.argv) > 2 else Path(__file__).resolve().parent)
    f_com, communes = lire(cog, "v_commune_2*.csv")
    f_comer, comer = lire(cog, "v_commune_comer_*.csv")
    f_dep, deps = lire(cog, "v_departement_*.csv")
    f_reg, regs = lire(cog, "v_region_*.csv")
    f_arr, arrs = lire(cog, "v_arrondissement_*.csv")
    source = "Source : Insee, Code officiel géographique, Licence Ouverte 2.0. Fichier généré par generer_cog.py : ne pas modifier à la main."

    # Communes, communes déléguées et associées. Pas les arrondissements municipaux (« Paris 1er Arrondissement »).
    noms = set()
    par_code = {}
    for c in communes:
        if c["TYPECOM"] in ("COM", "COMD", "COMA"):
            noms.add(c["LIBELLE"])   # avec l'article : « Le Havre »
            noms.add(c["NCCENR"])    # sans l'article : « Havre » n'est gardé que s'il diffère
        if c["TYPECOM"] == "COM":
            par_code[c["COM"]] = c["LIBELLE"]
    for c in comer:
        noms.add(c["LIBELLE"])
        par_code[c["COM_COMER"]] = c["LIBELLE"]
    # Un nom sans article n'est gardé que s'il est aussi le nom entier d'une commune.
    entiers = {c["LIBELLE"] for c in communes if c["TYPECOM"] in ("COM", "COMD", "COMA")} | {c["LIBELLE"] for c in comer}
    noms = sorted(n for n in noms if n in entiers)
    ecrire(sortie / "communes.txt", [
        "Communes françaises, communes déléguées et communes associées (nom entier, avec l'article).",
        f"Fichiers : {f_com}, {f_comer}.", source,
        "Usage : une proposition du modèle égale à un nom de commune n'est ni une société ni une adresse.",
    ], noms)

    # Chefs-lieux de région, de département et d'arrondissement.
    codes = {r["CHEFLIEU"] for r in regs} | {d["CHEFLIEU"] for d in deps} | {a["CHEFLIEU"] for a in arrs}
    villes = sorted({par_code[c] for c in codes if c in par_code})
    absents = sorted(c for c in codes if c not in par_code)
    if absents:
        print("chefs-lieux sans commune :", absents)
    ecrire(sortie / "villes.txt", [
        "Chefs-lieux de région, de département et d'arrondissement (préfectures et sous-préfectures).",
        f"Fichiers : {f_reg}, {f_dep}, {f_arr}, {f_com}.", source,
        "Usage : un de ces mots, seul, n'est pas pris pour un nom de personne.",
    ], villes)

    rd = sorted({r["LIBELLE"] for r in regs} | {d["LIBELLE"] for d in deps})
    ecrire(sortie / "regions_departements.txt", [
        "Régions et départements au 1er janvier du millésime.",
        f"Fichiers : {f_reg}, {f_dep}.", source,
        "Usage : un de ces noms, seul, n'est ni une société ni une personne.",
    ], rd)


if __name__ == "__main__":
    main()
