# Document neuf hors corpus : 20 données, 8 leurres. Fictif. Écrit avant toute lecture des sorties de la cli.
import json, sys
from pathlib import Path
from reportlab.lib.pagesizes import A4
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
import docx

def luhn_ok(s):
    t=0
    for i,c in enumerate(reversed(s)):
        d=int(c)
        if i%2==1:
            d*=2
            if d>9: d-=9
        t+=d
    return t%10==0
def luhn_complete(base):
    for k in '0123456789':
        if luhn_ok(base+k): return base+k
def cle_nir(base13): return 97-(int(base13)%97)
def iban_fr(banque,guichet,compte):
    rib=97-((89*int(banque)+15*int(guichet)+3*int(compte))%97)
    bban=f"{banque}{guichet}{compte}{rib:02d}"
    cle=98-(int(bban+"152700")%97)
    return f"FR{cle:02d}{bban}"
def gr4(s): return ' '.join(s[i:i+4] for i in range(0,len(s),4))
def iban_ok(s):
    s=s.replace(' ',''); r=s[4:]+s[:4]; return int(''.join(str(int(c,36)) for c in r))%97==1

NIR=f"2 87 08 29 019 154 {cle_nir('2870829019154'):02d}"
kb=cle_nir("1590175112033"); kf=(kb+7)%97 or 5
NIR_FAUX=f"1 59 01 75 112 033 {kf:02d}"
SIRET=luhn_complete("5234178060001"); assert luhn_ok(SIRET)
SIRET_E=f"{SIRET[:3]} {SIRET[3:6]} {SIRET[6:9]} {SIRET[9:]}"
FAUX14="83204175900027"
if luhn_ok(FAUX14): FAUX14="83204175900028"
assert not luhn_ok(FAUX14)
IBAN=iban_fr("15589","29719","04417302655"); IBAN_E=gr4(IBAN)
ib2=iban_fr("30004","00821","00010457392"); IBAN_FAUX=gr4("FR"+f"{(int(ib2[2:4])+11)%97:02d}"+ib2[4:])
assert iban_ok(IBAN_E) and not iban_ok(IBAN_FAUX)

L=[
"Assurances Maritimes du Ponant — agence de Brest",
"DÉCLARATION DE SINISTRE — DÉGÂT DES EAUX",
f"Sinistre n° 2026-DDE-004518, survenu le 3 novembre 2026. Contrat n° {FAUX14}.",
"",
"1. Assurée",
"Mme Solène Abgrall-Kerouédan, née le 9 août 1987 à Quimper, locataire.",
"Adresse du logement : 27 bis, impasse des Lavandières, 29200 Brest.",
"Téléphone : 02 98 44 71 36. Courriel : solene.abgrall@courriel-ponant.example",
f"Numéro de sécurité sociale : {NIR}",
f"Remboursement par virement sur le compte {IBAN_E}.",
"Véhicule gêné par l'intervention : immatriculation GK-417-ZT.",
"",
"2. Autres personnes",
"Le propriétaire du logement est Thibault de La Rochebrune (né le 21/01/1959),",
"qui habite au lieu-dit Ker Huella, 29860 Plabennec.",
"La fuite vient de l'appartement du dessus, occupé par NGUYEN Thi Mai.",
"Le syndic a reçu ce message : « bonjour, c'est bertrand quémeneur du troisième ».",
"",
"3. Intervention",
f"Entreprise : Plomberie Garrigue & Fils SARL, SIRET {SIRET_E},",
"3 chemin du Vieux-Moulin, 56100 Lorient.",
"Technicien : Youssef El Mansouri, portable +33 6 51 27 80 94,",
"y.elmansouri@garrigue-plomberie.example",
"Il a remplacé le groupe de sécurité de la chaudière Saunier Duval.",
"",
"4. Rappels",
"Une aide de l'Agence nationale de l'habitat peut financer les travaux.",
"En cas de litige, le Tribunal de proximité de Morlaix est compétent.",
f"Formulaire : le numéro de sécurité sociale a 15 chiffres, exemple de saisie {NIR_FAUX}.",
f"Formulaire : exemple de saisie d'un compte, {IBAN_FAUX}.",
]
D=[
("NOM","Solène Abgrall-Kerouédan",["Abgrall-Kerouédan","Solène Abgrall-Kerouedan","Solene Abgrall-Kerouedan"]),
("NOM","Thibault de La Rochebrune",["de La Rochebrune","La Rochebrune","Rochebrune"]),
("NOM","NGUYEN Thi Mai",["Nguyen Thi Mai"]),
("NOM","bertrand quémeneur",["Bertrand Quémeneur","bertrand quemeneur"]),
("NOM","Youssef El Mansouri",["El Mansouri"]),
("SOCIETE","Assurances Maritimes du Ponant",[]),
("SOCIETE","Plomberie Garrigue & Fils",["Plomberie Garrigue & Fils SARL","Plomberie Garrigue"]),
("ADRESSE","27 bis, impasse des Lavandières",["27 bis, impasse des Lavandières, 29200 Brest","27 bis impasse des Lavandières","impasse des Lavandières"]),
("ADRESSE","lieu-dit Ker Huella",["lieu-dit Ker Huella, 29860 Plabennec","Ker Huella"]),
("ADRESSE","3 chemin du Vieux-Moulin",["3 chemin du Vieux-Moulin, 56100 Lorient","chemin du Vieux-Moulin"]),
("TEL","02 98 44 71 36",["0298447136"]),
("TEL","+33 6 51 27 80 94",["+33651278094","6 51 27 80 94"]),
("EMAIL","solene.abgrall@courriel-ponant.example",[]),
("EMAIL","y.elmansouri@garrigue-plomberie.example",[]),
("DATE_NAISSANCE","9 août 1987",["9 aout 1987"]),
("DATE_NAISSANCE","21/01/1959",[]),
("NIR",NIR,[NIR.replace(' ','')]),
("IBAN",IBAN_E,[IBAN]),
("SIRET",SIRET_E,[SIRET]),
("PLAQUE","GK-417-ZT",["GK 417 ZT"]),
]
LE=[
("NUMERO",FAUX14,[]),
("NUMERO",IBAN_FAUX,[IBAN_FAUX.replace(' ','')]),
("NUMERO",NIR_FAUX,[NIR_FAUX.replace(' ','')]),
("INSTITUTION","Tribunal de proximité de Morlaix",[]),
("INSTITUTION","Agence nationale de l'habitat",["Agence nationale de l’habitat"]),
("VILLE","Quimper",[]),
("DATE","3 novembre 2026",[]),
("MARQUE","Saunier Duval",[]),
]
assert len(D)==20 and len(LE)==8
texte="\n".join(L)
for _,v,_ in D+LE: assert v in texte, v
out=Path(sys.argv[1])
pdfmetrics.registerFont(TTFont("A","/System/Library/Fonts/Supplemental/Arial.ttf"))
c=canvas.Canvas(str(out/"sinistre.pdf"),pagesize=A4); c.setFont("A",10.5); y=800
for l in L:
    c.drawString(50,y,l); y-=19
c.save()
d=docx.Document()
for l in L: d.add_paragraph(l)
d.save(str(out/"sinistre.docx"))
fich={}
for nom,typ in (("sinistre.pdf","pdf"),("sinistre.docx","docx")):
    fich[nom]={"type":typ,"description":"hors corpus","donnees":[{"id":f"D{i+1:02d}","valeur":v,"variantes":va,"categorie":c_,"emplacement":"corps"} for i,(c_,v,va) in enumerate(D)],
      "leurres":[{"id":f"L{i+1:02d}","valeur":v,"variantes":va,"type":t,"emplacement":"corps"} for i,(t,v,va) in enumerate(LE)]}
ref=json.load(open(sys.argv[2]))
ref["fichiers"]=fich; ref["description"]="Vérité du document hors corpus (contre-vérification étapes 3-4)"
json.dump(ref,open(out.parent/"verite.json","w"),ensure_ascii=False,indent=1)
(out.parent/"texte.txt").write_text(texte)
print(texte)
