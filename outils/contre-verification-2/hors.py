import json,sys
from pathlib import Path
from reportlab.lib.pagesizes import A4
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
import docx
O=Path(sys.argv[1])
def luhn(b):
    for k in '0123456789':
        t=0
        for i,c in enumerate(reversed(b+k)):
            d=int(c)*(2 if i%2 else 1); t+=d-9 if d>9 else d
        if t%10==0: return b+k
def iban(b,g,c):
    rib=97-((89*int(b)+15*int(g)+3*int(c))%97); bb=f"{b}{g}{c}{rib:02d}"
    s=f"FR{98-int(bb+'152700')%97:02d}{bb}"; return ' '.join(s[i:i+4] for i in range(0,len(s),4))
NIR=f"2 79 02 38 563 041 {97-int('2790238563041')%97:02d}"
S=luhn("8127340960002"); SIRET=f"{S[:3]} {S[3:6]} {S[6:9]} {S[9:]}"
IB=iban("16807","00412","08831256790")
PII=[("NOM","Apolline Grandvaux"),("NOM","Cyprien Esnault-Lebrun"),("NOM","Hadrien Pélissou"),("NOM","Oumar Diakhaté"),("NOM","Ludivine Cazeneuve-Roy"),("NOM","MARCHETTI Fiorella"),("NOM","Yann Le Goaziou"),("NOM","Noémie Tisserand"),
("SOCIETE","Menuiserie Grandvaux & Fils"),("SOCIETE","Mutuelle des Trois Rivières"),("SOCIETE","Cabinet Pélissou Expertise"),
("ADRESSE","14 ter, chemin des Tuileries, 38500 Voiron"),("ADRESSE","3, place du Champ-de-Mars, 73000 Chambéry"),("ADRESSE","BP 40127, 38009 Grenoble Cedex 1"),
("TEL","04 76 05 91 38"),("TEL","+33 6 71 82 40 15"),("TEL","07.49.33.60.28"),
("EMAIL","contact@menuiserie-grandvaux.example"),("EMAIL","y.legoaziou@boite-perso.example"),
("DATE_NAISSANCE","17 février 1979"),("DATE_NAISSANCE","02/11/1994"),("NIR",NIR),("IBAN",IB),("SIRET",SIRET),("PLAQUE","FT-806-QB")]
REF=["FV26/1187-B","BC-774120","C0049281","HAB.2019.55037","S2611-08843","73/26/00418","EXP_26_3391","2026-D-0915","26/01574","BL0098812"]
LEU=["contrat de travail","89-462","L. 113-1","depuis 2019","24 panneaux","1 284,60 €","12 janvier 2027","Tribunal judiciaire de Chambéry","NF EN 14351-1","salle 204"]
P=[["Menuiserie Grandvaux & Fils","14 ter, chemin des Tuileries, 38500 Voiron",f"SIRET : {SIRET} - Tél. 04 76 05 91 38","contact@menuiserie-grandvaux.example","",
"FACTURE N° FV26/1187-B","Client : Cyprien Esnault-Lebrun (code client C0049281)","3, place du Champ-de-Mars, 73000 Chambéry","Votre commande BC-774120, suivant devis 2026-D-0915","Bon de livraison : BL0098812","",
"Pose de 24 panneaux isolants conformes à la norme NF EN 14351-1.","Total à payer : 1 284,60 €, avant le 12 janvier 2027.",f"Règlement par virement : {IB}","Votre interlocutrice à l'atelier est Apolline Grandvaux."],
["Mutuelle des Trois Rivières","BP 40127, 38009 Grenoble Cedex 1","","Objet : votre contrat habitation n° HAB.2019.55037","Sinistre S2611-08843","","Monsieur,",
"Vous êtes assuré chez nous depuis 2019. En application de l'article L. 113-1","du code des assurances, nous avons mandaté un expert, Hadrien Pélissou,","du Cabinet Pélissou Expertise (rapport n° EXP_26_3391).","Il vous appellera depuis le +33 6 71 82 40 15.",
"Le véhicule stationné devant la façade, immatriculé FT-806-QB,","appartient à votre voisin Oumar Diakhaté, né le 02/11/1994.","Votre gestionnaire, Noémie Tisserand"],
["Tribunal judiciaire de Chambéry","CONVOCATION","Dossier n° 73/26/00418 - N° RG 26/01574","",
"MARCHETTI Fiorella, née le 17 février 1979,",f"numéro de sécurité sociale {NIR},","est convoquée en salle 204 au sujet de la rupture de son contrat de travail.","Elle sera assistée par Me Ludivine Cazeneuve-Roy.",
"Le témoin Yann Le Goaziou (07.49.33.60.28, y.legoaziou@boite-perso.example)","sera entendu le même jour.","Textes visés : loi n° 89-462 et ses décrets."]]
tout="\n".join("\n".join(p) for p in P)
for _,v in PII: assert v in tout,v
for v in REF+LEU: assert v in tout,v
json.dump({"pii":PII,"ref":REF,"leurres":LEU},open(O.parent/"verite.json","w"),ensure_ascii=False,indent=1)
pdfmetrics.registerFont(TTFont("A","/System/Library/Fonts/Supplemental/Arial.ttf"))
c=canvas.Canvas(str(O/"neuf.pdf"),pagesize=A4)
d=docx.Document()
for i,p in enumerate(P):
    y=780; c.setFont("A",11)
    for l in p: c.drawString(60,y,l); y-=20; d.add_paragraph(l)
    c.showPage()
    if i<2: d.add_page_break()
c.save(); d.save(O/"neuf.docx")
print(len(PII),len(REF),len(LEU))
