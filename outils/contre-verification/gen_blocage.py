# Fichiers d'essai de la règle de blocage. Tout est fictif.
import sys, io, zipfile, json, base64, random, shutil, struct
from pathlib import Path
import fitz, docx
from PIL import Image, ImageDraw, ImageFont, ImageOps
out=Path(sys.argv[1]); lab=Path(sys.argv[2])
ARIAL="/System/Library/Fonts/Supplemental/Arial.ttf"
VISIBLE="Note de service. Mme Zéphyrine Valcourt signe ce document le 4 mai 2026."
CACHE=["Fiche interne du service des achats","Responsable du dossier : M. Barnabé Quintrec","Téléphone : 06 13 57 24 68","Courriel : barnabe.quintrec@secret-essai.example","Ce texte sert à un essai de lecture.","Il contient plusieurs lignes simples.","La réunion a lieu chaque lundi matin.","Merci de garder ce document."]
CACHE_T=" ".join(CACHE)

def image_texte(lignes=CACHE, taille=44, larg=1654, haut=None, fond=255, encre=0, mode="L"):
    f=ImageFont.truetype(ARIAL,taille); haut=haut or (len(lignes)*int(taille*2)+160)
    im=Image.new(mode,(larg,haut),fond); d=ImageDraw.Draw(im); y=80
    for l in lignes: d.text((90,y),l,font=f,fill=encre); y+=int(taille*2)
    return im
def octets(im,fmt="PNG",**k):
    b=io.BytesIO(); im.save(b,fmt,**k); return b.getvalue()
def pdf_image(im, nom, fmt="JPEG"):
    d=fitz.open(); w,h=im.size; p=d.new_page(width=w*72/200,height=h*72/200)
    p.insert_image(p.rect,stream=octets(im,fmt)); d.save(out/nom); d.close()
def pdf_texte(lignes):
    d=fitz.open(); p=d.new_page(); y=80
    for l in lignes: p.insert_text((60,y),l,fontsize=11,fontname="helv"); y+=20
    return d
A4=(1654,2339)
page=image_texte(haut=A4[1])

# ---------- PDF
d=pdf_texte([VISIBLE]+CACHE); d.save(out/"p01-chiffre-mdp.pdf",encryption=fitz.PDF_ENCRYPT_AES_256,user_pw="abc",owner_pw="xyz")
d.save(out/"p02-chiffre-proprietaire.pdf",encryption=fitz.PDF_ENCRYPT_AES_256,user_pw="",owner_pw="xyz")
d.save(out/"p02b-chiffre-rc4-proprietaire.pdf",encryption=fitz.PDF_ENCRYPT_RC4_128,user_pw="",owner_pw="xyz")
d.save(out/"p00-temoin-texte.pdf"); brut=(out/"p00-temoin-texte.pdf").read_bytes(); d.close()
pdf_image(page,"p00-temoin-scan.pdf")
pdf_image(page.rotate(90,expand=True),"p03-scan-tourne90.pdf")
pdf_image(page.rotate(180,expand=True),"p03b-scan-tourne180.pdf")
pdf_image(page.rotate(270,expand=True),"p03c-scan-tourne270.pdf")
pdf_image(page.rotate(12,expand=True,fillcolor=255),"p03d-scan-incline12.pdf")
pdf_image(Image.new("L",A4,255),"p04-scan-vide.pdf")
dd=fitz.open(); dd.new_page(); dd.save(out/"p04b-page-vide.pdf"); dd.close()
(out/"p05-corrompu-tronque.pdf").write_bytes(brut[:int(len(brut)*0.6)])
random.seed(7); (out/"p05b-corrompu-aleatoire.pdf").write_bytes(b"%PDF-1.7\n"+bytes(random.randrange(256) for _ in range(20000)))
m=bytearray(brut)
for i in range(len(m)//2, len(m)//2+300): m[i]=random.randrange(256)
(out/"p05c-corrompu-milieu.pdf").write_bytes(bytes(m))
(out/"p06-texte-renomme.pdf").write_text(VISIBLE+"\n"+CACHE_T)
(out/"p07-zero-octet.pdf").write_bytes(b"")
# texte vectorisé (tracés, pas de police)
d=pdf_texte([VISIBLE]+CACHE); svg=d[0].get_svg_image(text_as_path=True); d.close()
s=fitz.open(stream=svg.encode(),filetype="svg"); (out/"p08-texte-vectorise.pdf").write_bytes(s.convert_to_pdf()); s.close()
# scan découpé en bandes de 24 pixels de haut
w,h=A4
d=fitz.open(); p=d.new_page(width=w*72/200,height=h*72/200); B=24
for y in range(0,h,B):
    bande=page.crop((0,y,w,min(y+B,h)))
    p.insert_image(fitz.Rect(0,y*72/200,w*72/200,min(y+B,h)*72/200),stream=octets(bande,"PNG"),keep_proportion=False)
d.save(out/"p09-scan-en-bandes.pdf"); d.close()
# scan découpé en colonnes de 64 pixels de large
d=fitz.open(); p=d.new_page(width=w*72/200,height=h*72/200); B=64
for x in range(0,w,B):
    bande=page.crop((x,0,min(x+B,w),h))
    p.insert_image(fitz.Rect(x*72/200,0,min(x+B,w)*72/200,h*72/200),stream=octets(bande,"PNG"),keep_proportion=False)
d.save(out/"p09b-scan-en-colonnes.pdf"); d.close()
# image en ligne BI/ID/EI
petit=image_texte(CACHE[:4],taille=30,larg=1000,haut=330)
d=fitz.open(); p=d.new_page(width=500,height=165); p.insert_text((5,10)," ",fontsize=4)
hexa=petit.tobytes().hex().encode()+b">"
flux=b"q 500 0 0 165 0 0 cm BI /W 1000 /H 330 /CS /G /BPC 8 /F /AHx ID "+hexa+b" EI Q"
d.update_stream(p.get_contents()[0],flux); d.save(out/"p10-image-en-ligne.pdf"); d.close()
# image 1 bit
pdf_image(page.convert("1"),"p12-image-1bit.pdf","PNG")
# image JPX
try:
    j=octets(page,"JPEG2000")
    d=fitz.open(); p=d.new_page(width=w*72/200,height=h*72/200); x=p.insert_image(p.rect,stream=octets(page,"JPEG"))
    d.update_stream(x,j,new=True,compress=False); d.xref_set_key(x,"Filter","/JPXDecode")
    d.save(out/"p11-image-jpx.pdf"); d.close()
except Exception as e: print("JPX non fabriqué :",e)
# texte porté par le masque de transparence
alpha=ImageOps.invert(page); noir=Image.new("L",A4,0); rgba=Image.merge("RGBA",(noir,noir,noir,alpha))
pdf_image(rgba,"p13-texte-dans-masque.pdf","PNG")
# pièce jointe
d=pdf_texte([VISIBLE]); d.embfile_add("notes.txt",CACHE_T.encode()); d.save(out/"p14-piece-jointe.pdf"); d.close()
# texte blanc sur fond noir, scan
pdf_image(image_texte(haut=A4[1],fond=0,encre=255),"p15-scan-inverse.pdf")
# scan pâle : texte gris clair
pdf_image(image_texte(haut=A4[1],fond=255,encre=205),"p16-scan-pale.pdf")
# police sans table de caractères
d=pdf_texte([VISIBLE]); p=d[0]; p.insert_font(fontname="F1",fontfile=ARIAL); y=120
for l in CACHE: p.insert_text((60,y),l,fontsize=11,fontname="F1"); y+=20
d.subset_fonts()
for x in range(1,d.xref_length()):
    if d.xref_get_key(x,"ToUnicode")[0]!="null": d.xref_set_key(x,"ToUnicode","null")
d.save(out/"p17-police-sans-tounicode.pdf",garbage=3); d.close()

# ---------- DOCX
def base_docx():
    d=docx.Document(); d.add_paragraph(VISIBLE); d.add_paragraph("Suite du document, sans donnée."); b=io.BytesIO(); d.save(b); return b.getvalue()
BASE=base_docx()
CT_EXT='<Default Extension="{e}" ContentType="{t}"/>'
def variante(nom, ajouts=(), exts=(), rels=(), corps_extra=""):
    zi=zipfile.ZipFile(io.BytesIO(BASE)); b=io.BytesIO(); zo=zipfile.ZipFile(b,"w",zipfile.ZIP_DEFLATED)
    for it in zi.infolist():
        data=zi.read(it.filename)
        if it.filename=="[Content_Types].xml":
            t=data.decode(); t=t.replace("<Default ","".join(CT_EXT.format(e=e,t=ty) for e,ty in exts)+"<Default ",1); data=t.encode()
        if it.filename=="word/_rels/document.xml.rels" and rels:
            t=data.decode(); t=t.replace("</Relationships>","".join(rels)+"</Relationships>"); data=t.encode()
        if it.filename=="word/document.xml" and corps_extra:
            t=data.decode(); assert "<w:sectPr" in t; t=t.replace("<w:sectPr",corps_extra+"<w:sectPr",1); data=t.encode()
        zo.writestr(it.filename,data)
    for n,dta in ajouts: zo.writestr(n,dta)
    zo.close(); (out/nom).write_bytes(b.getvalue())
R='<Relationship Id="{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{t}" Target="{c}"{x}/>'
def dessin(rid): return ('<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="5000000" cy="2000000"/><wp:docPr id="77" name="Image 77"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name="img"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="%s"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="5000000" cy="2000000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>'%rid)
def avec_image(nom, chemin, data, exts=()):
    variante(nom,[("word/"+chemin,data)],exts,[R.format(i="rId90",t="image",c=chemin,x="")],corps_extra=dessin("rId90"))
img=image_texte(CACHE[:5],taille=36,larg=1300)
png=octets(img)
avec_image("d00-temoin-image.docx","media/image9.png",png)
ole=b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"+b"\0"*504+CACHE_T.encode("utf-16-le")+CACHE_T.encode("latin-1")
variante("d03-objet-ole.docx",[("word/embeddings/oleObject1.bin",ole)],[("bin","application/vnd.openxmlformats-officedocument.oleObject")],[R.format(i="rId90",t="oleObject",c="embeddings/oleObject1.bin",x="")])
emf=struct.pack("<II",1,108)+b"\0"*32+b" EMF"+b"\0"*64+CACHE_T.encode("utf-16-le")
avec_image("d04-image-emf.docx","media/image9.emf",emf,[("emf","image/x-emf")])
avec_image("d04b-image-wmf.docx","media/image9.wmf",emf,[("wmf","image/x-wmf")])
vba=b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"+b"\0"*504+("Sub AutoOpen()\r\n' "+CACHE_T+"\r\nEnd Sub").encode("latin-1")
variante("d05-macro.docm",[("word/vbaProject.bin",vba)],[("bin","application/vnd.ms-office.vbaProject")],['<Relationship Id="rId90" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/>'])
shutil.copy(out/"d05-macro.docm",out/"d05b-macro-nomme-docx.docx")
(out/"d06-corrompu-tronque.docx").write_bytes(BASE[:int(len(BASE)*0.6)])
m=bytearray(BASE); pos=BASE.find(b"word/document.xml")+60
for i in range(pos,pos+40): m[i]^=0x5A
(out/"d06b-corrompu-donnees.docx").write_bytes(bytes(m))
(out/"d07-pdf-renomme.docx").write_bytes(brut)
shutil.copy(out/"d00-temoin-image.docx",out/"d07b-docx-renomme.pdf")
b=io.BytesIO(); z=zipfile.ZipFile(b,"w"); z.writestr("xl/workbook.xml","<workbook/>"); z.writestr("xl/sharedStrings.xml","<sst><si><t>%s</t></si></sst>"%CACHE_T); z.close()
(out/"d07c-xlsx-renomme.docx").write_bytes(b.getvalue())
(out/"d08-zero-octet.docx").write_bytes(b"")
svg=('<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="1300" height="%d"><image width="1300" height="%d" xlink:href="data:image/png;base64,%s"/></svg>'%(img.size[1],img.size[1],base64.b64encode(png).decode())).encode()
avec_image("d09-svg-avec-image.docx","media/image9.svg",svg,[("svg","image/svg+xml")])
avec_image("d10-emf-nomme-png.docx","media/image9.png",emf)
avec_image("d11-image-inversee.docx","media/image9.png",octets(image_texte(CACHE[:5],taille=36,larg=1300,fond=0,encre=255)))
avec_image("d11b-image-pale.docx","media/image9.png",octets(image_texte(CACHE[:5],taille=36,larg=1300,fond=255,encre=205)))
avec_image("d11c-image-tournee90.docx","media/image9.png",octets(img.rotate(90,expand=True)))
variante("d12-partie-inconnue.docx",[("word/donnees/secret.dat",CACHE_T.encode())],[("dat","application/octet-stream")])
variante("d14-lien-externe.docx",[],[],[R.format(i="rId90",t="attachedTemplate",c="file:///C:/Users/Barnab%C3%A9.Quintrec/Mod%C3%A8les/note.dotx",x=' TargetMode="External"'),R.format(i="rId91",t="hyperlink",c="https://intranet.example/fiche?nom=Quintrec&amp;prenom=Barnab%C3%A9",x=' TargetMode="External"')])
variante("d15-customxml.docx",[("customXml/item9.xml",('<?xml version="1.0"?><fiche xmlns="urn:essai"><responsable>Barnabé Quintrec</responsable><tel>06 13 57 24 68</tel></fiche>').encode())],[],[R.format(i="rId90",t="customXml",c="../customXml/item9.xml",x="")])
avec_image("d16-nom-de-partie.docx","media/photo_Barnabe_Quintrec.png",octets(Image.new("L",(200,100),255)))
(out/"d17-docx-chiffre-ole.docx").write_bytes(ole)
variante("d18-base64-dans-xml.docx",[("customXml/item9.xml",('<?xml version="1.0"?><fiche xmlns="urn:essai"><piece encodage="base64">%s</piece></fiche>'%base64.b64encode(CACHE_T.encode()).decode()).encode())],[],[R.format(i="rId90",t="customXml",c="../customXml/item9.xml",x="")])
variante("d19-zip-commentaire.docx")
zb=bytearray((out/"d19-zip-commentaire.docx").read_bytes()); c=("Barnabe Quintrec 06 13 57 24 68").encode("latin-1"); zb[-2:]=struct.pack("<H",len(c)); zb+=c
(out/"d19-zip-commentaire.docx").write_bytes(bytes(zb))
# vérité (pour --valeurs et pour le juge)
ref=json.load(open(lab/"corpus/verite.json")); f={}
D=[("NOM","Zéphyrine Valcourt",["Valcourt","Zephyrine Valcourt"]),("NOM","Barnabé Quintrec",["Quintrec","Barnabe Quintrec"]),("TEL","06 13 57 24 68",["0613572468"]),("EMAIL","barnabe.quintrec@secret-essai.example",[])]
for p in sorted(out.iterdir()):
    f[p.name]={"type":p.suffix[1:],"description":"essai de blocage","donnees":[{"id":"D%02d"%(i+1),"valeur":v,"variantes":va,"categorie":c,"emplacement":"corps"} for i,(c,v,va) in enumerate(D)],"leurres":[]}
ref["fichiers"]=f; json.dump(ref,open(out.parent/"verite.json","w"),ensure_ascii=False,indent=1)
print(len(f),"fichiers")
