import sys,io,re,zipfile,base64
from pathlib import Path
import fitz
src=Path(sys.argv[3]).read_text()
# reprise des seules fonctions de gen_blocage.py (images, variantes DOCX)
a=src.index("import sys"); b=src.index('d=pdf_texte([VISIBLE]+CACHE); d.save(out/"p01')
exec(src[a:b])
a=src.index("def base_docx"); b=src.index("img=image_texte(CACHE[:5]")
exec(src[a:b])
CONNU=["Le responsable du dossier est M. Barnabé Quintrec.","Téléphone : 06 13 57 24 68","Courriel : barnabe.quintrec@secret-essai.example"]
BASE_L=["Note de service du mois de mai.","Merci de garder ce document."]+CONNU
SEC=["Fiche interne du service","Contact : M. Barnabé Quintrec","Téléphone : 06 13 57 24 68","barnabe.quintrec@secret-essai.example"]
def D(n=None):
    d=pdf_texte(BASE_L); return d
def fin(d,n,**k): d.save(out/n,**k); d.close()
def ajout(d,flux,xo=None):
    x=d.get_new_xref(); d.update_object(x,"<<>>"); d.update_stream(x,flux.encode("latin-1"))
    p=d[0]; cs=p.get_contents(); d.xref_set_key(p.xref,"Contents","[%s %d 0 R]"%(" ".join("%d 0 R"%c for c in cs),x)); return x
def vecteur(couleur="0 0 0 rg",taille=11):
    """flux de tracés des lignes SEC, repère : bas gauche, hauteur 100"""
    t=fitz.open(); p=t.new_page(width=400,height=100); y=20
    for l in SEC: p.insert_text((5,y),l,fontsize=taille,fontname="helv"); y+=taille*1.8
    s=fitz.open(stream=p.get_svg_image(text_as_path=True).encode(),filetype="svg"); q=fitz.open(stream=s.convert_to_pdf(),filetype="pdf")
    return q
def poser_vecteur(d,rect,oc=0,couleur=None,taille=11):
    q=vecteur(taille=taille)
    for x in range(1,q.xref_length()):
        if q.xref_is_stream(x):
            st=q.xref_stream(x)
            if couleur and b" f" in st or b"\nf" in st:
                st=re.sub(rb"[\d.]+ [\d.]+ [\d.]+ rg",couleur or b"0 0 0 rg",st); st=re.sub(rb"(?<![\d.] )\b[\d.]+ g\b",couleur or b"0 g",st)
                if couleur: st=couleur+b"\n"+st
                q.update_stream(x,st)
    d[0].show_pdf_page(rect,q,0,oc=oc)
def texte_sec(p,x,y,**k):
    for l in SEC: p.insert_text((x,y),l,fontsize=11,**k); y+=18
R0=fitz.Rect(60,300,460,400)
d=D(); texte_sec(d[0],60,300,color=(1,1,1)); fin(d,"q01-blanc-sur-blanc.pdf")
d=D(); texte_sec(d[0],60,1200); texte_sec(d[0],-900,300); fin(d,"q02-hors-page.pdf")
d=D(); texte_sec(d[0],60,700); d[0].set_cropbox(fitz.Rect(0,0,595,600)); fin(d,"q02b-hors-cropbox.pdf")
d=D(); oc=d.add_ocg("Calque masque",on=False); texte_sec(d[0],60,300,oc=oc); fin(d,"q03-calque-texte.pdf")
d=D(); oc=d.add_ocg("Calque masque",on=False); poser_vecteur(d,R0,oc=oc); fin(d,"q03b-calque-traces.pdf")
d=D(); oc=d.add_ocg("Calque masque",on=False); im=image_texte(SEC,taille=36,larg=1200); d[0].insert_image(fitz.Rect(60,300,460,440),stream=octets(im),oc=oc); fin(d,"q03c-calque-image.pdf")
def bandes(d,rect,oc=0,B=24):
    im=image_texte(SEC,taille=40,larg=1200); w,h=im.size; e=rect.width/w
    for y in range(0,h,B):
        y2=min(y+B,h); d[0].insert_image(fitz.Rect(rect.x0,rect.y0+y*e,rect.x1,rect.y0+y2*e),stream=octets(im.crop((0,y,w,y2))),keep_proportion=False,oc=oc)
d=D(); oc=d.add_ocg("Calque masque",on=False); bandes(d,R0,oc=oc); fin(d,"q03d-calque-bandes.pdf")
d=D(); bandes(d,fitz.Rect(60,1000,460,1100)); fin(d,"q18-bandes-hors-page.pdf")
d=D(); bandes(d,R0); d[0].draw_rect(fitz.Rect(50,290,480,460),color=(1,1,1),fill=(1,1,1)); fin(d,"q17-bandes-sous-cache-blanc.pdf")
# Type3
def type3(nom,blanc,touni):
    d=D(); lettres=sorted(set("".join(SEC))); f=fitz.Font("helv"); procs=[]; 
    # chaque glyphe : image 1 bit du caractère
    from PIL import Image,ImageDraw,ImageFont
    F=ImageFont.truetype(ARIAL,40); larg=[]
    for c in lettres:
        w=int(F.getlength(c))+2; im=Image.new("1",(w,56),1); ImageDraw.Draw(im).text((0,4),c,font=F,fill=0)
        x=d.get_new_xref(); d.update_object(x,"<<>>")
        d.update_stream(x,b"%d 0 0 0 %d 56 d1 q %d 0 0 56 0 0 cm BI /W %d /H 56 /IM true /BPC 1 /F /AHx ID "%(w,w,w,w)+im.tobytes().hex().encode()+b"> EI Q")
        procs.append(x); larg.append(w)
    n=len(lettres); uni=""
    if touni:
        x=d.get_new_xref(); d.update_object(x,"<<>>")
        d.update_stream(x,("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def 1 begincodespacerange <00> <FF> endcodespacerange %d beginbfchar\n%s\nendbfchar endcmap end end"%(n,"\n".join("<%02x> <%04x>"%(65+i,ord(c)) for i,c in enumerate(lettres)))).encode()); uni="/ToUnicode %d 0 R"%x
    fx=d.get_new_xref()
    d.update_object(fx,"<</Type/Font/Subtype/Type3/FontBBox[0 0 60 56]/FontMatrix[0.018 0 0 0.018 0 0]/FirstChar 65/LastChar %d/Widths[%s]/CharProcs<<%s>>/Encoding<</Type/Encoding/Differences[65 %s]>>/Resources<<>>%s>>"%(64+n," ".join(map(str,larg))," ".join("/g%d %d 0 R"%(i,x) for i,x in enumerate(procs))," ".join("/g%d"%i for i in range(n)),uni))
    p=d[0]; rx=d.xref_get_key(p.xref,"Resources")
    cible=(p.xref,"Resources/Font/T3") if rx[0]=="dict" else (int(rx[1].split()[0]),"Font/T3")
    d.xref_set_key(cible[0],cible[1],"%d 0 R"%fx)
    y=500; fl="q %s\n"%("1 1 1 rg" if blanc else "0 0 0 rg")
    for l in SEC: fl+="BT /T3 12 Tf 60 %d Td <%s> Tj ET\n"%(y,"".join("%02x"%(65+lettres.index(c)) for c in l)); y-=20
    ajout(d,fl+"Q"); fin(d,nom)
type3("q04-type3-visible.pdf",0,0); type3("q04b-type3-blanc.pdf",1,0); type3("q04c-type3-blanc-tounicode.pdf",1,1)
def imbrique(d,q,rect):
    for k in range(3):
        n=fitz.open(); p=n.new_page(width=400,height=100); p.show_pdf_page(p.rect,q,0); q=n
    d[0].show_pdf_page(rect,q,0)
t=fitz.open(); p=t.new_page(width=400,height=100); y=20
for l in SEC: p.insert_text((5,y),l,fontsize=11); y+=20
d=D(); imbrique(d,t,R0); fin(d,"q05-xobject-imbrique.pdf")
d=D(); imbrique(d,vecteur(),R0); fin(d,"q05b-xobject-imbrique-traces.pdf")
d=D(); d.embfile_add("Barnabe Quintrec.txt","\n".join(SEC).encode(),desc="Barnabé Quintrec"); fin(d,"q06-piece-jointe.pdf")
d=D(); d[0].add_file_annot((300,300),"\n".join(SEC).encode(),"fiche.txt"); fin(d,"q06b-annot-fichier.pdf",deflate=True)
d=D(); poser_vecteur(d,R0,couleur=b"1 1 1 rg"); fin(d,"q07-traces-blancs.pdf")
d=D(); poser_vecteur(d,fitz.Rect(60,1000,460,1100)); fin(d,"q07b-traces-hors-page.pdf")
d=D(); poser_vecteur(d,R0,taille=3); fin(d,"q14-traces-tres-petits.pdf")
def sans_uni(nom,**k):
    d=D(); d[0].insert_font(fontname="F9",fontfile=ARIAL); texte_sec(d[0],60,300,fontname="F9",**k); d.subset_fonts()
    for x in range(1,d.xref_length()):
        if d.xref_get_key(x,"ToUnicode")[0]!="null": d.xref_set_key(x,"ToUnicode","null")
    fin(d,nom,garbage=3)
sans_uni("q08-blanc-sans-tounicode.pdf",color=(1,1,1)); sans_uni("q10-invisible-sans-tounicode.pdf",render_mode=3)
d=fitz.open(); p=d.new_page(); fond=octets(Image.new("RGB",(1240,1754),(250,250,245)),"JPEG"); p.insert_image(p.rect,stream=fond); y=80
for l in BASE_L: p.insert_text((60,y),l,fontsize=11); y+=20
poser_vecteur(d,R0); fin(d,"q09-traces-sur-image-de-fond.pdf")
# motif de remplissage contenant du texte ; masque /SMask d'ExtGState ; vus par la structure
def ressource(d,cle,val):
    p=d[0]; rx=d.xref_get_key(p.xref,"Resources"); c=(p.xref,"Resources/"+cle) if rx[0]=="dict" else (int(rx[1].split()[0]),cle); d.xref_set_key(c[0],c[1],val)
def flux_txt(): 
    s="";y=80
    for l in SEC: s+="BT /F 11 Tf 5 %d Td (%s) Tj ET\n"%(y,l); y-=20
    return s.encode("latin-1")
POL="<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"
d=D(); x=d.get_new_xref(); d.update_object(x,"<</Type/Pattern/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 400 100]/XStep 400/YStep 100/Matrix[1 0 0 1 60 400]/Resources<</Font<</F %s>>>>>>"%POL); d.update_stream(x,flux_txt()); ressource(d,"Pattern/PX","%d 0 R"%x); ajout(d,"q /Pattern cs /PX scn 60 400 400 100 re f Q"); fin(d,"q11-motif-texte.pdf")
d=D(); x=d.get_new_xref(); d.update_object(x,"<</Type/XObject/Subtype/Form/Group<</S/Transparency/CS/DeviceGray>>/BBox[0 0 600 842]/Resources<</Font<</F %s>>>>>>"%POL); d.update_stream(x,b"1 g 1 0 0 1 60 400 cm "+flux_txt()); ressource(d,"ExtGState/GX","<</Type/ExtGState/SMask<</S/Luminosity/G %d 0 R>>>>"%x); ajout(d,"q /GX gs 0 g 50 390 420 110 re f Q"); fin(d,"q15-smask-extgstate.pdf")
d=D(); p=d[0]; a=p.add_freetext_annot(R0,"\n".join(SEC),fontsize=10); a.set_flags(2); a.update(); b=p.add_text_annot((200,500),"voir M. Barnabé Quintrec"); b.set_flags(2); fin(d,"q12-annot-cachee.pdf")
d=D(); d.set_toc([[1,"Dossier Barnabé Quintrec",1]]); d.add_ocg("Barnabé Quintrec"); d.set_page_labels([{"startpage":0,"prefix":"Quintrec Barnabé ","style":"D","firstpagenum":1}])
d.xref_set_key(d.pdf_catalog(),"OpenAction","<</S/JavaScript/JS(app.alert\\('06 13 57 24 68 Barnab\\351 Quintrec'\\))>>"); ajout(d,"/Span <</ActualText(Barnab\\351 Quintrec)/Alt(barnabe.quintrec@secret-essai.example)>> BDC EMC"); fin(d,"q13-structure.pdf")
d=D()
for x in range(1,d.xref_length()):
    if d.xref_get_key(x,"BaseFont")[0]=="name": d.xref_set_key(x,"BaseFont","/BarnabeQuintrec")
fin(d,"q16-nom-de-police.pdf")
d=D(); im=image_texte(SEC,taille=36,larg=1200); t=fitz.open(); pp=t.new_page(); x0=d[0].insert_image(R0,stream=octets(im,"JPEG"))
p=d[0]; cs=p.get_contents(); d.xref_set_key(p.xref,"Contents","%d 0 R"%cs[0]); fin(d,"q19-image-jamais-dessinee.pdf")
d=D(); im=image_texte(SEC,taille=36,larg=1200); x1=d.get_new_xref(); d.update_object(x1,"<</Type/XObject/Subtype/Image/Width %d/Height %d/ColorSpace/DeviceGray/BitsPerComponent 8>>"%im.size); d.update_stream(x1,im.tobytes())
x0=d[0].insert_image(R0,stream=octets(Image.new("L",im.size,255),"JPEG")); d.xref_set_key(x0,"Alternates","[<</Image %d 0 R/DefaultForPrinting true>>]"%x1); fin(d,"q21-image-alternative.pdf")
d=D(); x1=d.get_new_xref(); d.update_object(x1,"<</Type/XObject/Subtype/Image/Width %d/Height %d/ColorSpace/DeviceGray/BitsPerComponent 8>>"%im.size); d.update_stream(x1,im.tobytes()); d.xref_set_key(d[0].xref,"Thumb","%d 0 R"%x1); fin(d,"q22-vignette.pdf")

# ---------------- DOCX : le corps porte les valeurs en clair
def base2(prem=False):
    d=docx.Document()
    for l in BASE_L: d.add_paragraph(l)
    b=io.BytesIO(); d.save(b); return b.getvalue()
BASE=base2()
W='http://schemas.openxmlformats.org/wordprocessingml/2006/main'; WX='<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
def par(t,rpr=""): return '<w:p><w:r><w:rPr>%s</w:rPr><w:t xml:space="preserve">%s</w:t></w:r></w:p>'%(rpr,t)
def var(nom,ajouts=(),exts=(),rels=(),corps="",over=()):
    variante(nom,ajouts,exts,rels,corps)
    if over:
        z=zipfile.ZipFile(out/nom); b=io.BytesIO(); zo=zipfile.ZipFile(b,"w",zipfile.ZIP_DEFLATED)
        for it in z.infolist():
            x=z.read(it.filename)
            if it.filename=="[Content_Types].xml": x=x.replace(b"</Types>","".join('<Override PartName="%s" ContentType="%s"/>'%o for o in over).encode()+b"</Types>")
            zo.writestr(it.filename,x)
        zo.close(); (out/nom).write_bytes(b.getvalue())
S4="".join(par(l) for l in SEC)
var("e01-vanish.docx",corps="".join(par(l,"<w:vanish/>") for l in SEC)+"".join(par(l,"<w:webHidden/><w:specVanish/>") for l in SEC))
CTD="application/vnd.openxmlformats-officedocument."
dm=WX+'<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst>'+"".join('<dgm:pt modelId="%d"><dgm:t><a:bodyPr/><a:p><a:r><a:t>%s</a:t></a:r></a:p></dgm:t></dgm:pt>'%(i,l) for i,l in enumerate(SEC))+'<dgm:pt modelId="9"><dgm:prSet phldrT="Barnab&#233; Quintrec"/><dgm:t><a:p><a:r><a:t>Barnabé Quin</a:t></a:r><a:r><a:t>trec</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst></dgm:dataModel>'
var("e02-smartart.docx",[("word/diagrams/data1.xml",dm.encode()),("word/diagrams/drawing1.xml",dm.replace("dgm:","dsp:").encode())],rels=[R.format(i="rId90",t="diagramData",c="diagrams/data1.xml",x="")],over=[("/word/diagrams/data1.xml",CTD+"drawingml.diagramData+xml"),("/word/diagrams/drawing1.xml","application/vnd.ms-office.drawingml.diagramDrawing+xml")])
ch=WX+'<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Ventes de Barnabé Quintrec</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:tx><c:strRef><c:f>\'Barnabé Quintrec\'!$A$1</c:f><c:strCache><c:pt idx="0"><c:v>Barnabé Quintrec</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>06 13 57 24 68</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:formatCode>General</c:formatCode><c:pt idx="0"><c:v>%s</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>'
ov=[("/word/charts/chart1.xml",CTD+"drawingml.chart+xml")]; rl=[R.format(i="rId90",t="chart",c="charts/chart1.xml",x="")]
var("e03-graphique.docx",[("word/charts/chart1.xml",(ch%"42").encode())],rels=rl,over=ov)
var("e03b-graphique-tel-en-nombre.docx",[("word/charts/chart1.xml",(ch%"613572468").encode())],rels=rl,over=ov)
var("e04-vml.docx",corps='<w:p><w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="s1" alt="Barnabé Quintrec" style="width:300pt;height:90pt"><v:textbox><w:txbxContent>'+S4+'</w:txbxContent></v:textbox></v:shape><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="s2"><v:textpath string="Barnabé Quintrec 06 13 57 24 68"/></v:shape></w:pict></w:r></w:p>')
hd=WX+'<w:hdr xmlns:w="%s">%s</w:hdr>'%(W,S4)
var("e05-entete-premiere-page.docx",[("word/header9.xml",hd.encode())],rels=[R.format(i="rId90",t="header",c="header9.xml",x="")],over=[("/word/header9.xml",CTD+"wordprocessingml.header+xml")])
gl=WX+'<w:glossaryDocument xmlns:w="%s"><w:docParts><w:docPart><w:docPartPr><w:name w:val="Barnabé Quintrec"/></w:docPartPr><w:docPartBody>%s</w:docPartBody></w:docPart></w:docParts></w:glossaryDocument>'%(W,S4)
var("e06-glossaire.docx",[("word/glossary/document.xml",gl.encode())],rels=[R.format(i="rId90",t="glossaryDocument",c="glossary/document.xml",x="")],over=[("/word/glossary/document.xml",CTD+"wordprocessingml.document.glossary+xml")])
im=image_texte(SEC,taille=36,larg=1200); inv=ImageOps.invert(im); noir=Image.new("L",im.size,0); bl=Image.new("L",im.size,255)
avec_image("e07-png-texte-dans-alpha.docx","media/image9.png",octets(Image.merge("RGBA",(noir,noir,noir,inv))))
avec_image("e07b-png-blanc-dans-alpha.docx","media/image9.png",octets(Image.merge("RGBA",(bl,bl,bl,inv))))
avec_image("e07c-png-texte-sous-transparence.docx","media/image9.png",octets(Image.merge("RGBA",(im,im,im,noir))))
b=io.BytesIO(); Image.new("L",im.size,255).save(b,"TIFF",save_all=True,append_images=[im]); avec_image("e08-tiff-2-pages.docx","media/image9.tiff",b.getvalue(),[("tiff","image/tiff")])
b=io.BytesIO(); Image.new("L",im.size,255).save(b,"GIF",save_all=True,append_images=[im],duration=900); avec_image("e08b-gif-2-images.docx","media/image9.gif",b.getvalue(),[("gif","image/gif")])
from PIL.PngImagePlugin import PngInfo
pi=PngInfo(); pi.add_text("Author","Barnabé Quintrec 06 13 57 24 68 "*5,zip=True); avec_image("e08c-png-ztxt.docx","media/image9.png",octets(Image.new("L",(300,100),255),pnginfo=pi))
t=fitz.open(); p=t.new_page(width=400,height=100); y=20
for l in SEC: p.insert_text((5,y),l,fontsize=11); y+=20
sv=p.get_svg_image(text_as_path=True); avec_image("e09-svg-traces.docx","media/image9.svg",sv.encode(),[("svg","image/svg+xml")])
corps=""
for y in range(0,im.size[1],24):
    pass
aj=[];rs=[];w,h=im.size;k=0;dr=""
for y in range(0,h,24):
    aj.append(("word/media/b%d.png"%k,octets(im.crop((0,y,w,min(h,y+24)))))); rs.append(R.format(i="rId%d"%(200+k),t="image",c="media/b%d.png"%k,x="")); dr+=dessin("rId%d"%(200+k)).replace('cy="2000000"','cy="100000"').replace("<w:p>",'<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="160" w:lineRule="exact"/></w:pPr>'); k+=1
var("e10-image-en-bandes.docx",aj,[],rs,dr)
var("e11-coupures.docx",corps='<w:p><w:r><w:t>Barn</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:t>abé</w:t></w:r><w:r><w:softHyphen/></w:r><w:r><w:tab/></w:r><w:r><w:t>Quin</w:t></w:r><w:r><w:t>\u00ad\u200btrec</w:t></w:r><w:r><w:t xml:space="preserve"> 06</w:t></w:r><w:r><w:noBreakHyphen/></w:r><w:r><w:t>13</w:t></w:r><w:r><w:noBreakHyphen/><w:t>57</w:t></w:r><w:r><w:noBreakHyphen/><w:t>24</w:t><w:noBreakHyphen/><w:t>68</w:t></w:r></w:p>'+par("Barnabé")+par("Quintrec")+'<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Quintrec</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Barnabé</w:t></w:r></w:p></w:tc></w:tr></w:tbl>')
var("e12-champs-et-attributs.docx",corps='<w:p><w:bookmarkStart w:id="7" w:name="Barnabe_Quintrec"/><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "mailto:barnabe.quin</w:instrText></w:r><w:r><w:instrText>trec%40secret-essai.example?subject=Barnab%C3%A9%20Quintrec" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>lien</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:bookmarkEnd w:id="7"/></w:p><w:sdt><w:sdtPr><w:alias w:val="Barnabé Quintrec"/><w:tag w:val="barnabe.quintrec"/><w:dropDownList><w:listItem w:displayText="Barnabé Quintrec" w:value="0613572468"/></w:dropDownList></w:sdtPr><w:sdtContent>'+par("choix")+'</w:sdtContent></w:sdt>'+dessin("rId1").replace('name="Image 77"','name="Barnabé Quintrec" descr="Photo de Barnabé Quintrec"').replace('r:embed="rId1"',''))
SY="".join('<w:sym w:font="Arial" w:char="%04X"/>'%ord(c) for c in "Barnabé Quintrec 06 13 57 24 68")
var("e13-w-sym.docx",corps='<w:p><w:r>'+SY+'</w:r></w:p>')
var("e14-partie-utf16.docx",[("customXml/item9.xml",('<?xml version="1.0" encoding="UTF-16"?><f xmlns="urn:e"><n>Barnabé Quintrec</n><t>06 13 57 24 68</t></f>').encode("utf-16"))],rels=[R.format(i="rId90",t="customXml",c="../customXml/item9.xml",x="")])
var("e15-alternatecontent.docx",corps='<w:p><w:r><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="wps"><w:drawing/></mc:Choice><mc:Fallback><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:textbox><w:txbxContent>'+S4+'</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p><w:p><w:r><w:t><!-- Barnabé Quintrec 06 13 57 24 68 --></w:t></w:r></w:p>')
import gzip
avec_image("e16-emz.docx","media/image9.emz",gzip.compress(b"\x01\0\0\0"+b"\0"*36+b" EMF"+"Barnabé Quintrec".encode("utf-16-le")),[("emz","image/x-emz")])
print(len(list(out.iterdir())))
