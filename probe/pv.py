# SPDX-License-Identifier: AGPL-3.0-only

# rough preview without the renderer: python pv.py out.jpg W H ex,ey,ez tx,ty,tz focal [...]
import numpy as np, sys, os
from PIL import Image, ImageDraw
if not os.path.exists('m.npz') or os.path.getmtime('m.npz')<os.path.getmtime('full.obj'):
    v=[];f=[]
    for l in open('full.obj'):
        if l[:2]=='v ': a=l.split(); v.append((float(a[1]),-float(a[3]),float(a[2])))
        elif l[:2]=='f ': f.append([int(x.split('/')[0])-1 for x in l.split()[1:4]])
    np.savez('m.npz',v=np.array(v,np.float32),f=np.array(f,np.int32))
m=np.load('m.npz'); V=m['v'].astype(float); F=m['f']; ims=[]
W,H=int(sys.argv[2]),int(sys.argv[3]); a=sys.argv[4:]
for i in range(0,len(a),3):
    e,t=[np.array([float(x) for x in s.split(',')]) for s in a[i:i+2]]; k=float(a[i+2])/36*W
    d=(t-e)/np.linalg.norm(t-e); r=np.cross(d,[0,0,1]); r/=np.linalg.norm(r); u=np.cross(r,d)
    P=V-e; z=P@d; x=W/2+k*(P@r)/np.maximum(z,.05); y=H/2-k*(P@u)/np.maximum(z,.05)
    T=F[(z[F]>.05).all(1)]; X=x[T];Y=y[T]
    T=T[(X.max(1)>0)&(X.min(1)<W)&(Y.max(1)>0)&(Y.min(1)<H)]
    n=np.cross(V[T[:,1]]-V[T[:,0]],V[T[:,2]]-V[T[:,0]]); n/=np.linalg.norm(n,axis=1)[:,None]+1e-12
    c=V[T].mean(1)-e; keep=(n*c).sum(1)<0; T=T[keep]; n=n[keep]
    L=np.array([-.5,-.65,.57]); s=.35+.65*np.clip(n@L,0,1); o=np.argsort(-z[T].mean(1))
    im=Image.new('RGB',(W,H),(200,220,238)); g=ImageDraw.Draw(im)
    for j in o:
        q=T[j]; b=s[j]; g.polygon([(x[p],y[p]) for p in q],fill=(int(175*b),int(115*b),int(75*b)))
    ims.append(im); print(len(T))
o=Image.new('RGB',(W*len(ims),H))
for i,im in enumerate(ims): o.paste(im,(i*W,0))
o.save(sys.argv[1],quality=85)
