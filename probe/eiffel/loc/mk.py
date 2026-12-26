# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
import sys
def script(name,size,views,fr=30):
    s=f"size {size}\nopen full.ddc\nquiet\nrun view.3d\nframes 8\nrun view.style_realistic\nrun view.gfx_quality\nrun ui.clean_screen\nframes 8\n"
    for n,c,f,v,x in views: s+=f"sky noon\ncam {c}\nrender reset preset=final focal={f} vertical={v} softness=2 ao_radius=1.2 ao_strength=0.7 ssr=on {x}\nframes {fr}\nshot {n}.png\n"
    open(name,'w').write(s)
