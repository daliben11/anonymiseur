import sys,fitz,zipfile,re,io,subprocess
sys.path.insert(0,sys.argv[1]); import chercher_fuite as c
from PIL import Image
def ocr(im):
    im.convert("RGB").save(sys.argv[2]+"/t.png"); return " ".join(subprocess.run([c.TESS,sys.argv[2]+"/t.png","stdout","-l","fra","--tessdata-dir",c.TD],capture_output=True).stdout.decode().split("\n"))
for m in sys.argv[3:]:
    print("=====",m)
    import os
    for f in ("t.anonymise.docx","t.anonymise.pdf","scan.anonymise.pdf"):
        q=f"{sys.argv[2]}/{m}/{f}"
        if not os.path.exists(q): print(f,"ABSENT"); continue
        if f.endswith("docx"):
            z=zipfile.ZipFile(q)
            for n in z.namelist():
                if re.search(r"document.xml$|header|comments.xml$|core.xml",n): print("  ",n,"|",re.sub(r"\s+"," ",re.sub(r"<[^>]+>"," ",z.read(n).decode()))[:640], "| auteur", re.findall(r'w:author="([^"]*)"',z.read(n).decode())[:1])
                if "media" in n: print("  ",n,"|",ocr(Image.open(io.BytesIO(z.read(n)))))
        else:
            d=fitz.open(q); p=d[0]; pm=p.get_pixmap(dpi=200); print("  ",f,"|",ocr(Image.frombytes("RGB",(pm.width,pm.height),pm.samples)),"| annots",[a.info["content"] for a in p.annots()],"| meta",d.metadata["title"],d.metadata["author"])
