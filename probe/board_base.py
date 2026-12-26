# SPDX-License-Identifier: AGPL-3.0-only

"""Boards for the README block 'Say this, get this'. Pictures and numbers come from the run folders; nothing is drawn into them but labels."""
import csv,sys
from pathlib import Path
from PIL import Image
from playwright.sync_api import sync_playwright
R=Path(__file__).parent; FO=(R/"../page/design/fonts").resolve(); OUT=R/"board"; OUT.mkdir(exist_ok=True)
CSS=f"""<meta charset=utf-8><style>
@font-face{{font-family:G;src:url({(FO/'geologica-latin.woff2').as_uri()});font-weight:100 900}}
@font-face{{font-family:M;src:url({(FO/'plexmono-500-latin.woff2').as_uri()})}}
*{{box-sizing:border-box;margin:0}}body{{background:transparent;font-family:G,'Segoe UI';color:#181c24}}
.b{{position:relative}}.p{{position:absolute;overflow:hidden;border-radius:9px;background:#fff;box-shadow:inset 0 0 0 1px #dde1e8}}
.p>img{{position:absolute;display:block}}.p:after{{content:"";position:absolute;inset:0;border-radius:9px;box-shadow:inset 0 0 0 1px #d5dae2;pointer-events:none}}
.t{{position:absolute;left:10px;top:10px;font:500 13px M;background:#ffffffee;border-radius:20px;padding:5px 11px 5px 9px;box-shadow:0 1px 4px #0002;white-space:nowrap;z-index:3}}
.t:before{{content:"";display:inline-block;width:7px;height:7px;border-radius:9px;background:#e8590c;margin-right:7px;vertical-align:1px}}
.l{{position:absolute;font-size:13.5px;font-weight:500;line-height:1.2;white-space:nowrap;z-index:2;background:#ffffffd9;border-radius:4px;padding:2px 5px}}
svg.o{{position:absolute;left:0;top:0;z-index:1}}
table{{border-collapse:collapse;width:100%;font-size:14px}}td,th{{padding:6.5px 4px;border-bottom:1px solid #e4e7ed;text-align:left}}th{{font-size:12px;font-weight:500;color:#5a6473}}td.n,th.n{{text-align:right;font-variant-numeric:tabular-nums}}
tr.s td{{font-weight:650;border-bottom:0;border-top:1.5px solid #181c24}}.x{{color:#c2410c;font-weight:650}}
.q{{position:absolute;font-size:17px;font-weight:550;line-height:1.3}}.q small{{display:block;font:500 12.5px M;color:#5a6473;margin-bottom:4px}}
</style>"""
def crop(src,box,name):
    p=OUT/f"_{name}.png"; Image.open(src).convert("RGB").crop(box).save(p); return p,box
def panel(x,y,w,h,img=None,tag="",labels=(),ring=None,fit="cover",extra="",dx=0,pad=0):
    """labels: (text, label x,y in panel px, target x,y in source picture px)"""
    s=""; o=""
    if img:
        p,(l,t,r,b)=img; k=(max if fit=="cover" else min)((w-2*pad)/(r-l),(h-2*pad)/(b-t)); iw,ih=(r-l)*k,(b-t)*k; ox,oy=(w-iw)/2+dx,(h-ih)/2
        s+=f'<img src="{p.as_uri()}" style="left:{ox}px;top:{oy}px;width:{iw}px">'
        P=lambda a,c:(ox+(a-l)*k,oy+(c-t)*k)
        for tx,lx,ly,ax,ay,sx,sy in labels:
            a,c=P(ax,ay); o+=f'<path d="M{sx} {sy}L{a:.1f} {c:.1f}" stroke="#181c24" stroke-width="1.1"/><circle cx="{a:.1f}" cy="{c:.1f}" r="2.6" fill="#e8590c" stroke="#fff"/>'
            s+=f'<div class="l" style="left:{lx}px;top:{ly}px">{tx}</div>'
        if ring:
            a,c=P(*ring[:2]); o+=f'<circle cx="{a:.1f}" cy="{c:.1f}" r="{ring[2]}" fill="none" stroke="#fff" stroke-width="5"/><circle cx="{a:.1f}" cy="{c:.1f}" r="{ring[2]}" fill="none" stroke="#e8590c" stroke-width="2.6"/>'
    return f'<div class="p" style="left:{x}px;top:{y}px;width:{w}px;height:{h}px">{s}<svg class="o" width="{w}" height="{h}">{o}</svg>{f"<div class=t>{tag}</div>" if tag else ""}{extra}</div>'
def shoot(name,w,h,html,scale=2):
    f=OUT/f"_{name}.html"; f.write_text(CSS+f'<div class="b" style="width:{w}px;height:{h}px">{html}</div>',encoding="utf-8")
    with sync_playwright() as pw:
        b=pw.chromium.launch(); g=b.new_page(viewport={"width":w,"height":h},device_scale_factor=scale); g.goto(f.as_uri()); g.wait_for_timeout(300)
        over=g.evaluate("[...document.querySelectorAll('.l,.t,.c')].filter(e=>{let r=e.getBoundingClientRect(),p=e.closest('.p').getBoundingClientRect();return r.right>p.right-2||r.bottom>p.bottom-2||r.left<p.left+2||r.top<p.top+2}).map(e=>e.innerText.slice(0,40))")
        g.screenshot(path=str(OUT/f"{name}.png"),omit_background=True); b.close()
    i=Image.open(OUT/f"{name}.png").convert("RGBA"); i.save(OUT/f"{name}.webp",quality=90,method=6); print(name,i.size,(OUT/f"{name}.webp").stat().st_size,"outside:",over)
def rows_b():
    G={"Top chord":["SHS 180x8",("top chord",)],"Bottom chord":["SHS 160x8",("bottom chord",)],"Diagonals":["CHS 114.3x5",("diagonal",)],"Posts":["CHS 88.9x4",("post",)],"Plates":["PL 8 to 20",("slot closing plate","spade plate","gusset plate","end plate","ridge splice plate")]}
    D=[r for r in csv.DictReader(open(R/"b/steel.csv")) if r["mark"]!="TOTAL"]; out=[]
    for k,(sz,parts) in G.items():
        q=[r for r in D if r["part"] in parts or (r["part"]=="slotted tube half" and r["section or size"].startswith(sz))]
        out.append((k,sz,sum(int(r["number"]) for r in q if r["part"]!="slotted tube half"),sum(float(r["mass kg"]) for r in q)))
    return out
def table_b(top):
    r=rows_b(); t=sum(x[3] for x in r)
    return f'<div class="c" style="position:absolute;left:18px;right:18px;top:{top}px"><table><tr><th>Part<th>Section<th class=n>Pieces<th class=n>kg</tr>'+"".join(f'<tr><td>{a}<td>{b}<td class=n>{c:,}<td class=n>{d:,.0f}</tr>' for a,b,c,d in r)+f'<tr class=s><td colspan=3>11 trusses, tubes and plates<td class=n>{t:,.0f}</tr></table></div>'
def b():
    F=R/"r/out/fb2"; hall=crop(F/"hall.png",(330,110,2130,1330),"hall"); jo=crop(F/"jo.png",(330,190,2200,1410),"jo")
    p=R/"b/sheet2.png"; sh=crop(p,(0,0)+Image.open(p).size,"sheetb")
    L=[("Post CHS 88.9x4",286,12,1236,260,284,23),("Diagonal CHS 114.3x5",294,40,1835,655,372,60),("Gusset plate 12 mm",306,194,1440,1090,305,205),("12 bolts M20",14,163,924,942,112,174),("Bottom chord SHS 160x8",14,264,640,1140,70,263)]
    H=300; a,c,g=400,450,13; k=375/450; ph=[(t,x*k,y*k-2,m,n,q*k,r*k) for t,x,y,m,n,q,r in L]; ph[1]=("Diagonal CHS 114.3x5",222,34,1835,655,308,54); ph[2]=("Gusset plate 12 mm",232,164,1440,1090,231,174)
    shoot("say-b",863,2*H+g,panel(0,0,a,H,hall,"The hall",ring=(889,619,17))+panel(a+g,0,c,H,jo,"One joint, taken out",L)+panel(0,H+g,a,H,sh,"Drawing",fit="contain",dx=16,pad=5)+panel(a+g,H+g,c,H,tag="Steel of all roof trusses",extra=table_b(50)))
    v,h=375,250
    shoot("say-b-phone",v,h*2+300*2+30,panel(0,0,v,h,hall,"The hall",ring=(889,619,16))+panel(0,h+10,v,h,jo,"One joint",ph)+panel(0,2*h+20,v,300,sh,"Drawing",fit="contain",dx=8,pad=5)+panel(0,2*h+330,v,300,tag="Steel of all roof trusses",extra=table_b(44)))
def rows_c():
    P=[{r["mark"] or "T":r for r in csv.DictReader(open(R/f"c/{v}/parts.csv"))} for v in ("v1","v2")]; kg=lambda r:f"{float(r['mass_total_kg']):.1f} kg"
    out=[("Beams",)+tuple(p["B1"]["section_or_size"] for p in P),("Bolts",)+tuple(f"{p['F1']['number']} × "+p["F1"]["section_or_size"].split(" gr")[0].replace(" x ","x") for p in P)]
    out+=[(n,)+tuple(f"{p[m]['number']} × "+p[m]["section_or_size"].replace("PL ","").replace(" x ","x") for p in P) for n,m in (("End plates","P1"),("Stiffeners","P2"),("Haunch flange","P4"))]
    return out,("Whole joint",)+tuple(kg(p["T"]) for p in P)
def table_c(small=False):
    r,t=rows_c(); h=("Part","Message 1","Message 2")
    return '<div class="c" style="position:absolute;left:%dpx;right:10px;top:46px"><table%s><tr>'%(10 if small else 18,' style="font-size:12.5px"' if small else "")+"".join(f"<th>{x}" for x in h)+"</tr>"+"".join(f'<tr><td>{a}<td>{b}<td class="{"x" if b!=c else ""}">{c}</tr>' for a,b,c in r)+f'<tr class=s><td>{t[0]}<td>{t[1]}<td class=x>{t[2]}</tr></table></div>'
def c():
    a,g,h,d=425,13,268,338; w3=(345,200,1868,1160); fv=(340,455,1690,1530); I=[]
    for v,o in (("v1","c1v"),("v2","c2v")): I.append((crop(R/f"r/out/{o}/whole.png",w3,"w"+v),crop(R/f"c/{v}/sheet.png",fv,"f"+v)))
    T=("1  The joint","2  Beams IPE 500, bolts M24")
    H="".join(panel(k*(a+g),0,a,h,I[k][0],T[k])+panel(k*(a+g),h+g,a,d,I[k][1],"Drawing "+str(k+1),fit="contain",pad=4) for k in (0,1))
    shoot("say-c",863,h+d+2*g+272,H+panel(0,h+d+2*g,863,272,tag="Parts list",extra=table_c()))
    v,h,d=375,236,298; H="";y=0
    for k in (0,1):
        H+=panel(0,y,v,h,I[k][0],T[k])+panel(0,y+h+10,v,d,I[k][1],"Drawing "+str(k+1),fit="contain",pad=4); y+=h+d+20
    shoot("say-c-phone",v,y+262,H+panel(0,y,v,262,tag="Parts list",extra=table_c(True)))
if __name__=="__main__":
    for n in sys.argv[1:]: globals()[n]()
