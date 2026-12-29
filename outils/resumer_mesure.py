# Résume un dossier de mesure de outils/mesurer_integration.sh.
# Usage : resumer_mesure.py <dossier de mesure>
# Les leurres de type NUMERO sont les références (facture, commande, dossier) : comptées à part.
# Lit les *.juge.json (juge controle_v3.py) et les rapports de la cli. N'écrit rien.
import json, sys, glob, os, collections
M = sys.argv[1]
for jf in sorted(glob.glob(os.path.join(M, "*.juge.json"))):
    nom = os.path.basename(jf)[:-len(".juge.json")]
    j = json.load(open(jf))
    g = j["global"]
    tot = collections.Counter(); sup = collections.Counter(); fuites = []; partiels = []
    for f in j["fichiers"]:
        orig = os.path.basename(f.get("origine") or f.get("sortie") or "")
        for l in f.get("leurres", []):
            genre = l.get("type", "?")
            tot[genre] += 1
            if l.get("statut") != "conserve":
                sup[genre] += 1
                if genre != "NUMERO": fuites.append(f"LEURRE {orig}:{genre}:{l.get('valeur')}:{l.get('statut')}")
        for e in f.get("entrees", []):
            et = e.get("statut", "")
            if et != "supprimee":
                fuites.append(f"{orig}:{e.get('categorie')}:{e.get('emplacement')}:{et}")
        for r in f.get("residus", []):
            partiels.append(f"{orig}:{json.dumps(r, ensure_ascii=False)[:160]}")
    print(f"== {nom} : verdict {j['verdict']}")
    t = g.get("total") or {}
    print(f"   données : {t.get('supprimees')}/{t.get('total')} supprimées, {t.get('fuites')} fuite(s), {t.get('non_controle')} non contrôlée(s), restes partiels forts {t.get('partiel_fort')}, faibles {t.get('partiel_faible')} ; leurres supprimés {g.get('leurres_supprimes_a_tort')}/{g.get('leurres_total')}")
    print("   leurres par genre (supprimés/total) : " + ", ".join(f"{k} {sup[k]}/{tot[k]}" for k in sorted(tot)))
    if fuites: print("   non supprimées : " + " | ".join(fuites))
    if partiels: print("   restes partiels : " + " | ".join(partiels))
    # rapports de la cli
    cat = collections.Counter(); temps = []; etats = collections.Counter()
    for rf in sorted(glob.glob(os.path.join(M, nom, "rapports", "*.rapport.json"))):
        r = json.load(open(rf)); etats[r["etat"]] += 1
        d = r.get("durees") or {}
        if d: temps.append((os.path.basename(r["entree"]), round(sum(d.values()), 2), round(d.get("controle", 0), 2)))
        for x in ((r.get("rapport") or {}).get("detections") or []): cat[x["categorie"]] += 1
    print("   cli : " + ", ".join(f"{k} {v}" for k, v in etats.items()) + " ; détections : " + ", ".join(f"{k} {v}" for k, v in sorted(cat.items())))
    print("   temps (total s, dont contrôle s) : " + " ; ".join(f"{n} {t} ({c})" for n, t, c in temps))
