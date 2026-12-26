# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
# south elevation of the whole tower as a drawing sheet of the same model (full.ddc)
import json,subprocess,sys,time
import fitz
D='C:/tmp/d2e/showcase/rel212/pkg/OpenConstructionDesign-v2.1.2/ddc.exe'; c=[]
def a(t,**k): k['title']='t%d'%len(c); c.append({'tool':t,'args':k})
def run(src,out):
    json.dump(c,open('el.json','w')); t=time.time()
    r=subprocess.run([D,'tool','--batch','el.json','--project',src,'--out',out,'--force'],capture_output=True,encoding='utf8',timeout=500); print((r.stdout+r.stderr)[-700:],round(time.time()-t),'s',flush=True); c.clear()
a('create_section',a=[-75,-72],b=[75,-72],depth=73)
a('edit_level',level=1,name='Ground')
for n,z in (('First platform',57.6),('Second platform',115.7),('Third platform',276.1),('Top',330)): a('create_level',name=n,elevation=z)
run('full.ddc','el1.ddc')
import sqlite3; print(sqlite3.connect('el1.ddc').execute("select * from view_def").fetchall()[:3])
v=sys.argv[1] if len(sys.argv)>1 else 'sections'
a('edit_sheets',views=[v],scale=1000,paper='fit',name='South elevation',hide=['grid'])
run('el1.ddc','el2.ddc')
for k in ('pdf',): print(subprocess.run([D,'open','el2.ddc','--export',k,'elev.'+k,'--force'],capture_output=True,encoding='utf8',timeout=500).stdout[-200:])
p=fitz.open('elev.pdf')[0]; print(p.rect); p.get_pixmap(dpi=100,colorspace=fitz.csGRAY).save('e.png')
