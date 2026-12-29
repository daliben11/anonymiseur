# Cherche des mots dans une sortie (PDF ou DOCX) par des chemins indépendants du produit :
# texte, octets des parties, flux décompressés, noms de parties, base64, rendu puis OCR (4 orientations, négatif).
# Usage : chercher_fuite.py <fichier> mot1 mot2 ...   (mots comparés sans accents, sans casse, sans espaces)
import sys, io, re, zipfile, zlib, base64, subprocess, tempfile, unicodedata, os, urllib.parse
from pathlib import Path
TESS="/opt/homebrew/bin/tesseract"; TD=os.environ.get("TESSDATA_PREFIX","/opt/homebrew/share/tessdata")
def plier(s):
    s=unicodedata.normalize("NFD",s.lower()); s="".join(c for c in s if unicodedata.category(c)!="Mn")
    return re.sub(r"[\s\u00a0._\-]+","",s)
def formes(b):
    out=[]
    for enc in ("utf-8","latin-1","utf-16-le","utf-16-be"):
        try: out.append(b.decode(enc,errors="ignore"))
        except Exception: pass
    return out
def ocr(im):
    from PIL import Image, ImageOps
    textes=[]
    im=im.convert("L")
    for neg in (False,True):
        base=ImageOps.invert(im) if neg else im
        for a in (0,90,180,270):
            r=base.rotate(a,expand=True) if a else base
            with tempfile.NamedTemporaryFile(suffix=".png",delete=False) as t: r.save(t.name)
            for psm in ("3","6"):
                try:
                    p=subprocess.run([TESS,t.name,"stdout","-l","fra","--tessdata-dir",TD,"--psm",psm],capture_output=True,timeout=120)
                    textes.append(p.stdout.decode("utf-8","ignore"))
                except Exception: pass
            os.unlink(t.name)
    return textes
def chercher(nom_canal, textes, mots, trouve):
    for t in textes:
        p=plier(t)
        for m in mots:
            if m in p: trouve.setdefault(m,set()).add(nom_canal)
def fouille_octets(canal, b, mots, trouve, prof=0):
    chercher(canal, formes(b), mots, trouve)
    chercher(canal+" (pourcent)", [urllib.parse.unquote(x) for x in formes(b)[:1]], mots, trouve)
    # base64
    for m in re.findall(rb"[A-Za-z0-9+/=]{40,}", b)[:200]:
        try: chercher(canal+" (base64)", formes(base64.b64decode(m+b"=="[: (4-len(m)%4)%4])), mots, trouve)
        except Exception: pass
    if b[:2]==b"PK" and prof<3:
        try:
            z=zipfile.ZipFile(io.BytesIO(b))
            for n in z.namelist():
                chercher(canal+" nom de partie", [n], mots, trouve)
                fouille_octets(canal+"!"+n, z.read(n), mots, trouve, prof+1)
        except Exception: pass
def docx(chemin, mots, trouve):
    from PIL import Image
    b=Path(chemin).read_bytes()
    chercher("zip brut", formes(b), mots, trouve)
    z=zipfile.ZipFile(io.BytesIO(b))
    for n in z.namelist():
        chercher("nom de partie", [n], mots, trouve)
        d=z.read(n)
        fouille_octets(n, d, mots, trouve)
        if n.lower().endswith(".xml") or n.lower().endswith(".rels"):
            chercher(n+" (sans balises)", [re.sub(r"<[^>]+>","",d.decode("utf-8","ignore"))], mots, trouve)
        try:
            im=Image.open(io.BytesIO(d)); im.load(); chercher(n+" (OCR)", ocr(im), mots, trouve)
        except Exception: pass
        for m in re.findall(rb"data:image/[a-z]+;base64,([A-Za-z0-9+/=]+)", d):
            try:
                im=Image.open(io.BytesIO(base64.b64decode(m))); chercher(n+" (image data: OCR)", ocr(im), mots, trouve)
            except Exception: pass
def pdf(chemin, mots, trouve):
    import fitz
    from PIL import Image
    b=Path(chemin).read_bytes()
    chercher("octets bruts", formes(b), mots, trouve)
    for m in re.finditer(rb"stream\r?\n", b):
        try: chercher("flux décompressé", formes(zlib.decompressobj().decompress(b[m.end():m.end()+5_000_000])), mots, trouve)
        except Exception: pass
    d=fitz.open(chemin)
    for i,p in enumerate(d):
        chercher(f"page {i+1} texte", [p.get_text(), p.get_text("rawdict").__str__()[:0]], mots, trouve)
        pm=p.get_pixmap(dpi=200); im=Image.frombytes("RGB",(pm.width,pm.height),pm.samples)
        chercher(f"page {i+1} rendu OCR", ocr(im), mots, trouve)
    try:
        for n in d.embfile_names(): chercher("pièce jointe", formes(d.embfile_get(n)), mots, trouve)
    except Exception: pass
    for x in range(1,d.xref_length()):
        try:
            s=d.xref_stream(x)
            if s: chercher(f"objet {x}", formes(s), mots, trouve)
            chercher(f"objet {x} dico", [d.xref_object(x)], mots, trouve)
        except Exception: pass
if __name__=="__main__":
    chemin=sys.argv[1]; mots=[plier(m) for m in sys.argv[2:]]; trouve={}
    try:
        (pdf if chemin.lower().endswith(".pdf") else docx)(chemin, mots, trouve)
    except Exception as e:
        print("ERREUR_LECTURE", e); sys.exit(2)
    if trouve:
        for m,c in trouve.items(): print("FUITE", m, "|", "; ".join(sorted(c))[:300])
        sys.exit(1)
    print("rien trouvé")
