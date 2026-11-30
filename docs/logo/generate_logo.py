import math, sys
W=512
def mirror_path(d):
    # yalnız mutlak M/C/L/Q/Z ve sayı çiftleri
    import re
    out=[];toks=re.findall(r'[A-Za-z]|-?[0-9.]+',d)
    i=0;expect_x=True
    for t in toks:
        if t.isalpha():
            if out: out.append(' ')
            out.append(t); expect_x=True; continue
        v=float(t)
        if expect_x: out.append(f"{W-v:g} ")
        else: out.append(f"{v:g} ")
        expect_x=not expect_x
    return ''.join(out).strip()
def bez(p0,p1,p2,p3,t):
    u=1-t
    return tuple(u**3*a+3*u*u*t*b+3*u*t*t*c+t**3*d for a,b,c,d in zip(p0,p1,p2,p3))
def bez_d(p0,p1,p2,p3,t):
    u=1-t
    return tuple(3*u*u*(b-a)+6*u*t*(c-b)+3*t*t*(d-c) for a,b,c,d in zip(p0,p1,p2,p3))
# kollar: (segmentler, kalınlık)
tentacles=[
  ([((208,286),(150,292),(104,282),(96,240)),((96,240),(92,208),(122,198),(140,216))],32),
  ([((196,352),(134,368),(76,356),(62,306)),((62,306),(56,274),(84,262),(100,278))],30),
]
def tentacle_svg(segs,w,mirror=False):
    d="M{} {} ".format(*segs[0][0])+" ".join("C{} {} {} {} {} {}".format(*s[1],*s[2],*s[3]) for s in segs)
    if mirror: d=mirror_path(d)
    out=[f'<path d="{d}" fill="none" stroke="url(#navy)" stroke-width="{w}" stroke-linecap="round"/>']
    # vantuzlar: iç kenar (eğrinin sağ normali), uca doğru küçülen
    n=0
    for si,s in enumerate(segs):
        for k in range(1,5):
            t=k/5
            x,y=bez(*s,t); dx,dy=bez_d(*s,t); L=math.hypot(dx,dy) or 1
            nx,ny=-dy/L,dx/L
            prog=(si+t)/len(segs)
            r=5.2*(1-0.55*prog)
            off=w/2-r-2
            px,py=x+nx*off,y+ny*off
            if mirror: px=W-px
            out.append(f'<circle cx="{px:.1f}" cy="{py:.1f}" r="{r:.1f}" fill="#7f93bd" opacity="0.75"/>')
    return "\n".join(out)
T="\n".join(tentacle_svg(s,w)+"\n"+tentacle_svg(s,w,True) for s,w in tentacles)
body="M256 150 C330 150 362 230 370 300 C380 382 350 440 256 444 C162 440 132 382 142 300 C150 230 182 150 256 150Z"
belly="M256 226 C314 226 338 300 338 352 C338 408 302 434 256 434 C210 434 174 408 174 352 C174 300 198 226 256 226Z"
foot="M150 410 C114 418 98 450 118 468 C140 486 224 482 248 462 C260 450 246 420 214 412 C194 407 168 406 150 410Z"
head="M150 162 C144 122 148 80 164 50 L206 92 C222 86 239 84 256 84 C273 84 290 86 306 92 L348 50 C364 80 368 122 362 162 C358 218 314 250 256 250 C198 250 154 218 150 162Z"
inner_ear="M170 76 L194 98 C184 104 176 112 170 122 C166 106 166 90 170 76Z"
face="M180 168 C180 134 208 120 256 120 C304 120 332 134 332 168 C332 208 302 232 256 232 C210 232 180 208 180 168Z"
whisk=[(166,176,104,164),(166,190,106,196)]
def mirror_line(l): return (W-l[0],l[1],W-l[2],l[3])
svg=f'''<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <title>Branch</title>
  <desc>Branch uygulama simgesi: Octocat başı, Tux gövdesi, ahtapot kolları ve göbekte git dal motifi.</desc>
  <defs>
    <linearGradient id="navy" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#34466d"/><stop offset="1" stop-color="#1b2540"/>
    </linearGradient>
    <linearGradient id="bodyg" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#33456b"/><stop offset="1" stop-color="#18213a"/>
    </linearGradient>
    <linearGradient id="belly" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#d9e0ec"/>
    </linearGradient>
    <linearGradient id="foot" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffb04a"/><stop offset="1" stop-color="#e5680c"/>
    </linearGradient>
    <linearGradient id="face" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#fbd7c2"/><stop offset="1" stop-color="#f2bea3"/>
    </linearGradient>
    <radialGradient id="shade" cx="0.5" cy="0.35" r="0.65">
      <stop offset="0.6" stop-color="#000" stop-opacity="0"/><stop offset="1" stop-color="#000" stop-opacity="0.18"/>
    </radialGradient>
  </defs>
  <ellipse cx="256" cy="476" rx="150" ry="13" fill="#1b2540" opacity="0.22"/>
  <g id="tentacles">
{T}
  </g>
  <path d="{body}" fill="url(#bodyg)"/>
  <path d="{belly}" fill="url(#belly)"/>
  <path d="{belly}" fill="url(#shade)"/>
  <g id="git-branch" fill="none" stroke-linecap="round" stroke-linejoin="round">
    <path d="M238 300 L238 398" stroke="#24324f" stroke-width="9"/>
    <path d="M238 382 C238 356 278 360 278 330 L278 318" stroke="#24324f" stroke-width="9"/>
    <circle cx="238" cy="298" r="12" fill="#3382f5" stroke="#24324f" stroke-width="5"/>
    <circle cx="238" cy="402" r="12" fill="#ffffff" stroke="#24324f" stroke-width="5"/>
    <circle cx="278" cy="312" r="12" fill="#f08a1c" stroke="#24324f" stroke-width="5"/>
  </g>
  <path d="{foot}" fill="url(#foot)"/>
  <path d="{mirror_path(foot)}" fill="url(#foot)"/>
  <path d="M146 444 C170 436 198 432 222 440" fill="none" stroke="#ffffff" stroke-opacity="0.35" stroke-width="5" stroke-linecap="round"/>
  <path d="M366 444 C342 436 314 432 290 440" fill="none" stroke="#ffffff" stroke-opacity="0.35" stroke-width="5" stroke-linecap="round"/>
  <path d="{head}" fill="url(#navy)"/>
  <path d="{inner_ear}" fill="#4a5f8c" opacity="0.7"/>
  <path d="{mirror_path(inner_ear)}" fill="#4a5f8c" opacity="0.7"/>
  <path d="{face}" fill="url(#face)"/>
  <g id="whiskers" stroke="#24324f" stroke-width="5" stroke-linecap="round">
{chr(10).join(f'    <line x1="{a}" y1="{b}" x2="{c}" y2="{d}"/>' for a,b,c,d in whisk+[mirror_line(l) for l in whisk])}
  </g>
  <g id="eyes">
    <ellipse cx="222" cy="168" rx="17" ry="22" fill="#ffffff"/>
    <ellipse cx="290" cy="168" rx="17" ry="22" fill="#ffffff"/>
    <ellipse cx="224" cy="172" rx="10.5" ry="14.5" fill="#1b2540"/>
    <ellipse cx="288" cy="172" rx="10.5" ry="14.5" fill="#1b2540"/>
    <circle cx="228" cy="164" r="4" fill="#ffffff"/>
    <circle cx="292" cy="164" r="4" fill="#ffffff"/>
  </g>
  <ellipse cx="200" cy="200" rx="11" ry="6.5" fill="#ef8f7c" opacity="0.45"/>
  <ellipse cx="312" cy="200" rx="11" ry="6.5" fill="#ef8f7c" opacity="0.45"/>
  <ellipse cx="256" cy="196" rx="9" ry="6.5" fill="#1b2540"/>
  <path d="M241 208 Q256 222 271 208" fill="none" stroke="#1b2540" stroke-width="4.5" stroke-linecap="round"/>
</svg>
'''
open(sys.argv[1],'w').write(svg)
# sembolik (tek renk, küçük boyutlar için): silüet + yüz boşluğu
sym=f'''<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 512 512">
  <g fill="#2e3436">
    <path d="{body}"/>
    <path d="{head}"/>
    <path d="{foot}"/><path d="{mirror_path(foot)}"/>
  </g>
  <g fill="none" stroke="#2e3436" stroke-linecap="round" stroke-width="34">
    <path d="M208 286 C150 292 104 282 96 240 C92 208 122 198 140 216"/>
    <path d="{mirror_path("M208 286 C150 292 104 282 96 240 C92 208 122 198 140 216")}"/>
  </g>
  <path d="{face}" fill="#ffffff"/>
  <path d="{belly}" fill="#ffffff" opacity="0.0"/>
  <g fill="#2e3436"><ellipse cx="222" cy="170" rx="16" ry="21"/><ellipse cx="290" cy="170" rx="16" ry="21"/></g>
</svg>
'''
open(sys.argv[2],'w').write(sym)
