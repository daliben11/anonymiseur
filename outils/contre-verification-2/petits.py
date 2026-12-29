import fitz,sys
from pathlib import Path
V=Path(sys.argv[1])
d=fitz.open();p=d.new_page()
for i,l in enumerate(["Note interne. M. Barnabé Quintrec","Numéro de sécurité sociale : 1 59 01 75 112 033 51","Merci."]): p.insert_text((60,80+20*i),l)
d.save(V/"course/in/nir.pdf")
