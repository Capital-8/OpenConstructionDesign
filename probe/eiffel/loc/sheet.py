# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
import sys
from PIL import Image
d,crop,w=sys.argv[1],[int(x) for x in sys.argv[2].split(',')],int(sys.argv[3]); fs=sys.argv[4:]
ims=[Image.open(f'{d}/{f}.png').convert('RGB') for f in fs]
ims=[i.crop((crop[0],crop[1],i.width-crop[2],i.height-crop[3])) for i in ims]; ims=[i.resize((w,i.height*w//i.width),3) for i in ims]
n=min(3,len(ims)); h=ims[0].height; o=Image.new('RGB',(n*(w+8),-(-len(ims)//n)*(h+8)),'white')
for k,i in enumerate(ims): o.paste(i,(k%n*(w+8),k//n*(h+8)))
o.save(d+'/c.jpg',quality=80)
