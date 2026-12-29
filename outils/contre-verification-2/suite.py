import sys,fitz,zipfile,io,re
sys.path.insert(0,sys.argv[1]); import chercher_fuite as c
from PIL import Image
mots=["quintrec","barnabe","0613572468"]
# q17 : retirer le cache blanc de la SORTIE
d=fitz.open("neuf/fusion/q17-bandes-sous-cache-blanc.pdf.d/q17-bandes-sous-cache-blanc.anonymise.pdf"); p=d[0]
for x in p.get_contents():
    s=d.xref_stream(x); d.update_stream(x,re.sub(rb"(?m)^\s*(f\*?|B\*?|b\*?)\s*$|(?<=\s)(f\*?|B\*?|b\*?)(?=\s)",b" n ",s))
d=fitz.open(stream=d.tobytes(),filetype="pdf"); pm=d[0].get_pixmap(dpi=200); T={}; c.chercher("sans cache",c.ocr(Image.frombytes("RGB",(pm.width,pm.height),pm.samples)),mots,T); print("q17 images",len(d[0].get_images()),T)
# n6
z=zipfile.ZipFile("neuf/fusion2/n6-svg-traces-seul.docx.d/n6-svg-traces-seul.anonymise.docx"); s=z.read("word/media/image9.svg"); pm=fitz.open(stream=s,filetype="svg")[0].get_pixmap(dpi=200); T={}; c.chercher("svg",c.ocr(Image.frombytes("RGBA" if pm.alpha else "RGB",(pm.width,pm.height),pm.samples)),mots,T); print("n6",T)
