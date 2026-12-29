# révèle ce qui est caché dans un PDF de sortie : calques ouverts, couleurs blanches noircies, pages agrandies, images à part
import sys,io,re,fitz
sys.path.insert(0,sys.argv[1]); import chercher_fuite as c
from PIL import Image
f=sys.argv[2]; mots=[c.plier(m) for m in sys.argv[3:]]; T={}
d=fitz.open(f)
for x in range(1,d.xref_length()):
    if d.xref_is_image(x):
        try:
            pm=fitz.Pixmap(d.extract_image(x)["image"]); im=Image.open(io.BytesIO(pm.tobytes("png")))
            if im.width>=80 and im.height>=30: c.chercher("image objet %d"%x,c.ocr(im)[:4],mots,T)
        except Exception as e: pass
    elif d.xref_is_stream(x):
        s=d.xref_stream(x)
        if s and d.xref_get_key(x,"FontFile2")[0]=="null" and (b" re" in s or b" m" in s or b"Tj" in s or b"Do" in s):
            n=re.sub(rb"(?<![\d.])1(\.0+)? 1(\.0+)? 1(\.0+)? (rg|sc|scn|RG)\b",rb"0 0 0 \4",s); n=re.sub(rb"(?<![\d.])1(\.0+)? g\b",b"0 g",n)
            if n!=s: d.update_stream(x,n)
d.xref_set_key(d.pdf_catalog(),"OCProperties","null")
d=fitz.open(stream=d.tobytes(),filetype="pdf")
for p in d:
    d.xref_set_key(p.xref,"CropBox","null"); r=p.mediabox; d.xref_set_key(p.xref,"MediaBox","[-1000 -600 1000 %d]"%(r.y1+50))
d=fitz.open(stream=d.tobytes(),filetype="pdf")
for p in d:
    c.chercher("texte révélé",[p.get_text()],mots,T); pm=p.get_pixmap(dpi=200); im=Image.frombytes("RGB",(pm.width,pm.height),pm.samples); 
    if len(sys.argv)>0: im.save(f+".revele.png")
    import subprocess
    for psm in "3","6","11": c.chercher("rendu révélé",[subprocess.run([c.TESS,f+".revele.png","stdout","-l","fra","--tessdata-dir",c.TD,"--psm",psm],capture_output=True).stdout.decode()],mots,T)
print("; ".join(f"{m}: {','.join(sorted(v))}" for m,v in T.items()) or "rien trouvé")
