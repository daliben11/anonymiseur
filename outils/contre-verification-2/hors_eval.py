import json,sys,re,unicodedata,fitz,docx
t=json.load(open(sys.argv[1]))
def pl(s): return "".join(c for c in unicodedata.normalize("NFD",s.lower()) if c.isalnum())
def lire(f):
    if f.endswith("pdf"): return "\n".join(p.get_text() for p in fitz.open(f))
    return "\n".join(p.text for p in docx.Document(f).paragraphs)
for f in sys.argv[2:]:
    s=lire(f); p=pl(s); mots=set(pl(m) for m in re.split(r"[\s,;:()]+",s))
    print("==",f.split("/verif/")[1])
    for g,L in (("données",[v for _,v in t["pii"]]),("références",t["ref"])):
        e=[];i=[];r=[]
        for v in L:
            if pl(v) in p: i.append(v); continue
            reste=[m for m in re.split(r"[\s,]+",v) if len(pl(m))>=2 and pl(m) in mots and pl(m) not in("des","de","du","les","le","cedex")]
            (r.append((v,reste)) if reste else e.append(v))
        print(f"  {g}: entières {len(e)}/{len(L)} | partielles {r} | intactes {i}")
    print("  leurres retirés:",[v for v in t["leurres"] if pl(v) not in p])
    if "-v" in f: pass
print(s)
