# SPDX-License-Identifier: AGPL-3.0-only

"""say.html: the block in the README's own context (section before and after), GitHub markdown, light and dark, desktop and phone."""
import json,re,subprocess
from pathlib import Path
W=Path(__file__).parent.parent; S=Path("C:/tmp/d2e/showcase/say"); D=S/"../page/design"; O=Path("C:/tmp/d2e/covers/say"); O.mkdir(exist_ok=True)
T=(W/"README.md").read_text(encoding="utf-8"); a=T.index("### Timber reading hall"); b=T.index("## Say this, get this"); c=T.index("## Draw by hand"); e=T.index("## Who it is for")
def md(t):
    q=S/"req.json"; q.write_text(json.dumps({"text":t,"mode":"markdown"}),encoding="utf-8")
    r=subprocess.run(["gh","api","-X","POST","/markdown","--input",str(q)],capture_output=True,timeout=90); assert not r.returncode,r.stderr; return r.stdout.decode()
css=(D/"gm.css").read_text(encoding="utf-8");
for m in ("dark","light"): css,n=re.subn(r'@media \(prefers-color-scheme: %s\) \{\s*\.markdown-body, \[data-theme="%s"\]'%(m,m),'@media all {\n  .markdown-body[data-theme="%s"]'%m,css); assert n,m
V=[p for p in ("b","c") if (S/f"text_{p}.md").exists()]
import shutil
N={"b":"B in Say this, get this","c":"C in part 3, An agent without MCP"}; H=""
OLD='<div style="max-width:912px;background:#b42318;color:#fff;font:700 20px Segoe UI;padding:14px 18px;margin:0 0 10px">Old hall: the pictures and numbers of B will be replaced. Please do not choose by this state.</div>'
for v in V:
    for f in (f"say-{v}.webp",f"say-{v}-phone.webp"): shutil.copy(S/"board"/f,O/f)
    x0,x1,x2=(T[a:b],T[c:e],0) if v=="b" else (T[T.index("**A recorded run.** The same agent on the same office, this time"):T.index("<details>\n<summary><b>Single tools")],T[T.index("<details>\n<summary><b>Single tools"):T.index("## What AI agents built")],0)
    h=md(x0+(S/f"text_{v}.md").read_text(encoding="utf-8")+"\n\n"+x1); h=re.sub(r'<a [^>]*href="[^"]*(?:docs/images|/say-)[^"]*"[^>]*>\s*(<img[^>]*>)\s*</a>',r"\1",h)
    for th in ("light","dark"):
        for w,n in ((912,"desktop"),(390,"phone")):
            x=h.replace("docs/images/",W.as_uri()+"/docs/images/")
            x=x.replace("IMG_SAY",("say/say-%s.webp" if w>700 else "say/say-%s-phone.webp")%v)
            H+=f'<h1 class="k">{N[v]} · {th} · {n}</h1>{OLD if v=='b' else ''}<div class="w {th}" style="width:{w}px"><article class="markdown-body" data-theme="{th}" style="padding:{32 if w>700 else 16}px">{x}</article></div>'
(Path("C:/tmp/d2e/covers")/"say.html").write_text(f'<!doctype html><meta charset="utf-8"><title>Say this, get this</title><style>{css}\nbody{{margin:0;padding:20px;background:#8b929c}}.k{{font:600 18px Segoe UI;margin:26px 0 8px}}.w{{margin:0}}.markdown-body{{box-sizing:border-box}}.markdown-body img{{max-width:100%}}.octicon-link{{display:none}}</style>{H}',encoding="utf-8")
print("ok",V)
