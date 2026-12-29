import sys,io,zipfile
from pathlib import Path
src=Path("gen_neuf.py").read_text(); SRC=src; out_t=Path("termes/in"); out2=Path("neuf2/in")
sys.argv=["x",str(out2),sys.argv[1],sys.argv[2]]
exec(src[:src.index('d=D(); texte_sec(d[0],60,300,color=(1,1,1)); fin(d,"q01')])
# --- termes
C=["Compte rendu du Projet Atlas","Le Projet  Atlas avance. projet_atlas et PROJET-ATLAS aussi. ProjetAtlas collé.","Chaudière Saunier Duval posée par M. Paul Duval, 06 13 57 24 68.","Mme Claire Saunier habite 14 rue des Lilas, 38000 Grenoble.","Courriel : claire.saunier@poste.example","La société Duval Conseil suit le dossier avec Paul Duval et Claire Saunier."]
import datetime
d=docx.Document(); 
for l in C: d.add_paragraph(l)
s=d.sections[0]; s.header.paragraphs[0].text="En-tête Projet Atlas - Paul Duval"
d.core_properties.title="Projet Atlas de Paul Duval"; d.core_properties.author="Claire Saunier"
b=io.BytesIO(); image_texte(["Schéma du Projet Atlas","Contact Paul Duval","Matériel Saunier Duval"],taille=40,larg=1200).save(b,"PNG"); b.seek(0); d.add_picture(b)
p=d.add_paragraph("texte commenté"); d.add_comment(p.runs,text="Voir Projet Atlas avec Paul Duval",author="Claire Saunier",initials="CS")
d.save(out_t/"t.docx")
f=fitz.open(); p=f.new_page()
for i,l in enumerate(C): p.insert_text((50,80+20*i),l,fontsize=10)
p.insert_text((50,30),"En-tête Projet Atlas - Paul Duval",fontsize=9); p.add_text_annot((300,300),"Voir Projet Atlas avec Paul Duval")
f.set_metadata({"title":"Projet Atlas de Paul Duval","author":"Claire Saunier"}); f.save(out_t/"t.pdf")
pdf_image(image_texte(C,taille=34,larg=1654,haut=2339),"scan.pdf"); (out2/"scan.pdf").rename(out_t/"scan.pdf")
# --- valeurs jamais détectées ailleurs
TXT=["Note de service du mois de mai.","Merci de garder ce document.","La réunion a lieu chaque lundi matin.","Le service reste ouvert."]
def T():
    d=pdf_texte(TXT); return d
d=fitz.open(); p=d.new_page(); fond=octets(Image.new("RGB",(1240,1754),(250,250,245)),"JPEG"); p.insert_image(p.rect,stream=fond); y=80
for l in TXT: p.insert_text((60,y),l,fontsize=11); y+=20
poser_vecteur(d,R0); fin(d,"n1-traces-sur-fond-seules.pdf")
d=T(); poser_vecteur(d,R0,couleur=b"1 1 1 rg"); fin(d,"n2-traces-blancs-seuls.pdf")
d=T(); texte_sec(d[0],60,300,color=(1,1,1)); fin(d,"n3-texte-blanc-seul.pdf")
d=T(); oc=d.add_ocg("C",on=False); poser_vecteur(d,R0,oc=oc); fin(d,"n4-calque-traces-seul.pdf")
a=SRC.index("def base2("); b=SRC.index("S4="); exec(SRC[a:b])
B1="".join(par(l) for l in TXT)
BASE=base_docx()
im=image_texte(SEC,taille=36,larg=1200); noir=Image.new("L",im.size,0)
avec_image("n5-sous-transparence-seul.docx","media/image9.png",octets(Image.merge("RGBA",(im,im,im,noir))))
t=fitz.open(); p=t.new_page(width=400,height=100); y=20
for l in SEC: p.insert_text((5,y),l,fontsize=11); y+=20
sv=p.get_svg_image(text_as_path=True); avec_image("n6-svg-traces-seul.docx","media/image9.svg",sv.encode(),[("svg","image/svg+xml")])
# --- cas réels de blocage sans issue
BASE=base2()
var("b1-signet.docx",corps='<w:p><w:bookmarkStart w:id="7" w:name="Barnabe_Quintrec"/><w:r><w:t>x</w:t></w:r><w:bookmarkEnd w:id="7"/></w:p>')
var("b2-champ-mailto.docx",corps='<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "mailto:barnabe.quintrec@secret-essai.example" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>lien</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>')
var("b3-champ-mailto-objet.docx",corps='<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "mailto:x@y.example?subject=Barnab%C3%A9%20Quintrec" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>lien</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>')
var("b4-liste-deroulante.docx",corps='<w:sdt><w:sdtPr><w:alias w:val="Barnabé Quintrec"/><w:dropDownList><w:listItem w:displayText="Barnabé Quintrec" w:value="0613572468"/></w:dropDownList></w:sdtPr><w:sdtContent>'+par("choix")+'</w:sdtContent></w:sdt>')
var("b5-texte-remplacement.docx",corps='<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:docPr id="5" name="Barnabé Quintrec" descr="Photo de Barnabé Quintrec"/></wp:inline></w:drawing></w:r></w:p>')
