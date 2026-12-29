import sys,zipfile,io,re,fitz
sys.path.insert(0,sys.argv[1]); import chercher_fuite as c
from PIL import Image
V=sys.argv[2]; mots=["quintrec","barnabe","0613572468"]
def o(n,suf="neuf/fusion/%s.d/%s.anonymise.docx"): return zipfile.ZipFile(f"{V}/"+suf%(n+".docx",n))
def dit(n,ims):
    T={}; [c.chercher("ocr",c.ocr(i),mots,T) for i in ims]; print(n,sorted(T))
z=o("e09-svg-traces"); s=z.read([x for x in z.namelist() if x.endswith("svg")][0]); pm=fitz.open(stream=s,filetype="svg")[0].get_pixmap(dpi=200); im=Image.frombytes("RGB" if not pm.alpha else "RGBA",(pm.width,pm.height),pm.samples); im.save(V+"/neuf/e09.png"); dit("e09 svg rendu",[im])
x=o("e13-w-sym").read("word/document.xml").decode(); t="".join(chr(int(h,16)) for h in re.findall(r'<w:sym [^>]*w:char="([0-9A-Fa-f]+)"',x)); print("e13 w:sym décodé :",t)
x=o("e03b-graphique-tel-en-nombre").read("word/charts/chart1.xml").decode(); print("e03b :",re.findall(r"<c:v>([^<]*)",x))
for n in("e07-png-texte-dans-alpha","e07b-png-blanc-dans-alpha","e07c-png-texte-sous-transparence"):
    im=Image.open(io.BytesIO(o(n).read("word/media/image9.png"))); im.load(); print(n,im.mode); r=im.convert("RGBA"); r.save(f"{V}/neuf/{n}.png")
    for fond in ((255,)*4,(0,0,0,255)): b=Image.new("RGBA",r.size,fond); b.alpha_composite(r); dit(f"  sur fond {fond[0]}",[b.convert("L")])
    dit("  RVB seul",[r.convert("RGB")]); dit("  alpha seul",[r.split()[3]])
for n in("e10-image-en-bandes","e12-champs-et-attributs","e15-alternatecontent","e14-partie-utf16"): print(n,[l.strip() for l in open(f"{V}/neuf/fusion/{n}.docx.d.out") if "zone" in l.lower() or "valeur" in l.lower() or "partie" in l.lower()][:4])
