struct Music {
    shape: vec4f,
    levels: vec4f,
    travel: f32,
    pulse: f32,
    harmony: vec3f,
    recall: f32,
    tone: f32,
}

fn rotate(v: vec2f, angle: f32) -> vec2f {
    let sc = vec2f(sin(angle),cos(angle));
    return vec2f(dot(v,vec2f(sc.y,-sc.x)),dot(v,sc));
}

fn music(w: vec2f) -> Music {
    let a = stage.decks[0];
    let b = stage.decks[1];
    let shape = a.shape*w.x + b.shape*w.y;
    let levels = a.levels*w.x + b.levels*w.y;
    var pitch = vec3f(0.);
    for (var i=0u; i<12u; i++) {
        let p = a.pitch[i/4u][i%4u]*w.x + b.pitch[i/4u][i%4u]*w.y;
        let angle = f32(i) * 3.66519143;
        pitch += p*vec3f(cos(angle),sin(angle),sin(2.*angle));
    }
    let phase = vec2f(a.clock.y,b.clock.y);
    let pulse = dot(exp(-fract(phase)*9.),w);
    let recall = dot(vec2f(a.change.y,b.change.y),w);
    let tone = dot(vec2f(a.mixer.y,b.mixer.y),w);
    return Music(shape,levels,stage.view.w,pulse,pitch,recall,tone);
}

fn hash(p:vec2f)->f32 {
    var h=fract(vec3f(p.xyx)*vec3f(0.1031,0.1030,0.0973));
    h+=dot(h,h.yzx+33.33);
    return fract((h.x+h.y)*h.z);
}

fn noise(uv:vec2f)->f32 {
    let q=floor(uv);
    let f=fract(uv);
    let u=f*f*(3.-2.*f);
    return mix(mix(hash(q),hash(q+vec2f(1,0)),u.x),mix(hash(q+vec2f(0,1)),hash(q+1.),u.x),u.y);
}

fn mist(p:vec2f)->f32 {
    let q=rotate(p,0.63)*2.07;
    let r=rotate(q,0.94)*2.18;
    return 0.55*noise(p)+0.29*noise(q)+0.16*noise(r);
}

fn palette(t:f32)->vec3f {
    return 0.52+0.48*cos(vec3f(0.4,2.3,4.5)+t);
}

fn sky(ray:vec3f,sun:vec3f,m:Music)->vec3f {
    let daylight=max(dot(ray,sun),0.);
    let cloud=mist(ray.xz/(abs(ray.y)+0.16)*1.12+vec2f(m.travel*0.022,0.));
    let vapor=smoothstep(0.32,0.8,cloud);
    let haze=exp(-abs(ray.y)*4.2);
    let night=smoothstep(0.38,0.92,m.shape.y+0.17*m.recall);
    let blue=mix(vec3f(0.002,0.003,0.019),vec3f(0.004,0.001,0.009),night);
    let dusk=vec3f(0.71,0.095,0.016);
    let rim=mix(vec3f(0.048,0.065,0.16),dusk,pow(daylight,3.));
    var c=mix(blue,rim,haze);
    c+=vapor*mix(vec3f(0.035,0.052,0.12),vec3f(0.64,0.17,0.05),daylight*daylight)*0.38;
    c+=vec3f(1.0,0.35,0.08)*(pow(daylight,12.)*0.18+pow(daylight,170.)*0.68+pow(daylight,1400.)*5.);
    let zenith=palette(2.0+11.*m.shape.w)*vec3f(0.23,0.29,0.38);
    return mix(c,c*vec3f(0.14,0.042,0.31)+zenith*(vapor+0.08)*haze,night);
}

struct Terrain {
    direction: vec2f,
    phase: f32,
    curl: f32,
    width: f32,
    height: f32,
    order: f32,
}

fn landscape(m:Music)->Terrain {
    let mode=rotate(vec2f(1.,0.),m.shape.w*2.4+0.24*m.harmony.z);
    let shape=sin(6.28*m.shape+vec4f(1.2,1.,2.,3.));
    return Terrain(mode,m.travel*0.24,0.48+0.25*shape.y+0.22*m.tone,
                   0.11+0.12*m.shape.z+0.09*m.levels.x,
                   1.25+3.9*smoothstep(0.18,0.85,m.shape.y)+0.32*m.recall,4.3+1.8*shape.z);
}

fn field(p:vec3f,g:Terrain)->vec4f {
    let axis=p.z*0.38;
    let bank=sin(axis+g.phase*0.32);
    let x=p.x+0.65*bank;
    let side=select(-1.,1.,x>0.);
    let z=p.z+side*2.4;
    let cell=floor(z/8.+0.5);
    let local=z-cell*8.;
    let seed=hash(vec2f(cell,side));
    let growth=0.5+0.5*sin(2.4*cell+side+2.2*g.curl+0.09*g.phase);
    let span=1.35+seed*1.36;
    let crest=smoothstep(0.9,4.,g.height);
    let twist=side*(g.curl*bank+0.23*sin(0.64*p.y+seed*4.));
    let center=4.5+0.74*seed+1.15*sin(0.24*g.phase+cell*1.77)-0.32*crest;
    let q=rotate(vec2f(abs(x)-center,local),twist+0.5*g.direction.x);
    let base=vec3f(q.x, (p.y-0.6-g.height*0.26)/(0.64+0.48*seed+0.58*crest),q.y);
    let r=length(base.xy);
    let polar=atan2(base.y,base.x);
    let petals=3.+floor(seed*5.);
    let vein=cos(petals*polar + 1.4*base.z + g.phase);
    let vane=cos(petals*polar-1.8*base.z-g.phase*0.58);
    let rib=r-span-(0.23+0.31*crest)*vein-0.14*sin(2.*base.z-g.phase);
    let ripple=base.z+0.50*sin(polar*3.+g.phase*0.54)+0.32*vein;
    let lip=length(vec2f(rib*0.85,ripple*0.53))-(0.48+g.width*0.58);
    let fluting=3.9*ripple+0.19*sin(6.*rib)+0.21*cos(polar*9.+g.phase);
    let fold=abs(fract(fluting+0.5)-0.5)/3.9;
    let shell=max(lip,fold-0.029-g.width*0.038);
    let bone=length(vec2f(rib,ripple*0.72))-0.26;
    let trunk=rotate(base.xz,base.y*0.46+seed*2.);
    let shoot=length(trunk-vec2f(0.55*sin(base.y+g.phase),0.45*cos(1.68*base.y)))-0.54-0.1*vein;
    let phyllotaxis=abs(fract(base.y*2.25+0.38*atan2(trunk.y,trunk.x)+0.08*g.phase)-0.5);
    let frond=length(trunk)-0.57-0.46*vane-0.31*sin(base.y*1.8+g.phase);
    let spire=max(min(shoot,max(frond,phyllotaxis*0.32-0.042)),base.y-2.5-2.4*seed);
    let bloom=smoothstep(0.16,0.84,growth);
    let distance=min(min(shell,bone)+0.58*bloom,spire+1.43*(1.-bloom));
    let lace=cos(7.*polar-g.phase+0.86*base.z)*sin(g.order*base.z+rib);
    let stone=p.y+0.1+0.29*sin(1.2*p.x+axis)*cos(1.06*p.z);
    let edge=abs(x)-3.15-1.3*seed;
    let bed=max(stone,-edge);
    let ceiling=7.4-2.3*crest+1.25*cos(axis*1.76+g.phase)+0.54*cos(p.x*1.6);
    let mirror=abs(p.y-ceiling);
    let web=dot(sin(p*vec3f(0.72,1.23,0.81)+g.phase*0.23),cos(p.zxy*vec3f(0.86,0.45,0.62)));
    let bridge=max(abs(web)*0.41-0.11,mirror-0.93);
    let vault=max(bridge,0.29-0.48*crest);
    let lower=min(min(distance,bed),vault);
    let wall=max(0.035,4.-abs(local));
    return vec4f(min(lower*0.59,wall),rib,ripple,select(lace,-2.,bed<min(distance,vault)));
}

fn normal(p:vec3f,g:Terrain,eps:f32)->vec3f {
    let a=vec2f(1.,-1.)*eps;
    return normalize(a.xyy*field(p+a.xyy,g).x+a.yyx*field(p+a.yyx,g).x+
                     a.yxy*field(p+a.yxy,g).x+a.xxx*field(p+a.xxx,g).x);
}

fn trace(eye:vec3f,ray:vec3f,limit:f32,g:Terrain)->vec2f {
    var t=0.02;
    var glow=0.;
    for(var i=0;i<112;i++){
        let p=eye+ray*t;
        let d=field(p,g).x;
        if d<0.0012+0.00045*t {return vec2f(t,glow);}
        glow+=0.0014*exp(-6.*d);
        t+=max(d,0.001);
        if t>limit {break;}
    }
    return vec2f(limit,glow);
}

fn radiance(eye:vec3f,ray:vec3f,sun:vec3f,hit:vec2f,g:Terrain,m:Music,limit:f32)->vec3f{
    let atmosphere=sky(ray,sun,m);
    let warm=vec3f(1.0,0.34,0.09);
    let mistColor=vec3f(0.26,0.39,0.76);
    if hit.x>=limit {return atmosphere+mistColor*hit.y;}
    let p=eye+ray*hit.x;
    let h=field(p,g);
    let n=normal(p,g,0.002+hit.x*0.0006);
    let view=clamp(dot(n,-ray),0.,1.);
    let rim=pow(1.-view,3.);
    let ao=clamp(0.3+2.6*field(p+n*0.32,g).x+0.63*field(p+n*0.88,g).x,0.13,1.);
    let baseLight=clamp(n.y*0.36+0.46,0.,1.);
    let key=max(dot(n,sun),0.);
    let gloss=max(dot(reflect(ray,n),sun),0.);
    let layers=sin(h.y*27.+h.z*11.+g.phase+0.84*h.w);
    let film=palette(4.6*view+3.6*h.z+1.55*h.y+0.51*layers+9.*m.shape.w+0.6*m.harmony.x);
    let grain=mist(vec2f(1.25*p.x+0.49*p.y,0.84*p.z-0.38*p.y));
    let body=mix(vec3f(0.002,0.005,0.012),vec3f(0.044,0.10,0.12),0.12+0.83*grain);
    let sheen=0.024+0.31*rim+0.015*layers;
    var c=(body*0.44+film*sheen)*(baseLight*mistColor+key*vec3f(1.,0.64,0.39)*1.25)*ao;
    let reflected=sky(reflect(ray,n),sun,m);
    c+=reflected*mix(0.10,0.73,rim)*ao;
    c+=warm*(pow(gloss,42.)+1.6*pow(gloss,200.))*ao;
    let q=p*vec3f(0.64,0.79,0.46)+vec3f(g.phase*0.17,0.,-g.phase*0.23);
    let a=cos(q*vec3f(3,4,5));
    let b=cos(q*vec3f(5,3,4));
    let mode=a.x*a.y*a.z-b.x*b.y*b.z+0.16*m.harmony.y;
    let nodal=exp(-19.*abs(mode))*smoothstep(0.04,0.23,abs(h.y));
    let engraving=pow(0.5+0.5*cos(79.*h.z+34.*h.y+6.*mode),8.);
    let fingers=pow(0.5+0.5*cos(36.*h.y+7.*h.w+g.phase+2.*layers),12.);
    let wire=exp(-25.*abs(abs(h.y)-0.41));
    let light=mix(vec3f(0.06,0.89,1.),vec3f(1.,0.15,0.035),smoothstep(-0.5,0.65,h.w+0.5*m.harmony.y));
    let chase=pow(0.5+0.5*cos(2.6*p.z+g.phase*4.+h.z*2.),5.);
    let flash=0.15+1.6*m.levels.w+0.84*m.pulse;
    c+=light*flash*(nodal*(0.1+0.65*chase)+0.07*chase+0.41*wire+0.16*fingers)*(0.26+0.74*ao);
    c+=vec3f(0.78,0.33,0.08)*engraving*(0.15+0.6*chase)*(0.12+rim);
    c+=film*pow(max(dot(n,normalize(vec3f(-0.66,0.12,-0.75))),0.),5.)*0.24;
    if h.w < -1.5 {c=vec3f(0.018,0.025,0.038)*(0.7+grain)*baseLight+reflected*rim*0.38;}
    let fog=1.-exp(-hit.x*(0.036+0.014*m.shape.z));
    return mix(c,atmosphere,fog)+mistColor*hit.y;
}

fn scene(uv:vec2f,w:vec2f)->vec3f {
    let m=music(w);
    let g=landscape(m);
    let yaw=stage.view.z+0.72*sin(g.phase*0.43)+0.36*g.direction.y;
    let height=1.62+0.77*sin(0.32*g.phase)+1.46*m.shape.z;
    let orbit=rotate(vec2f(0.,1.),yaw-stage.view.z)-rotate(vec2f(0.,1.),yaw);
    let eye=vec3f(0.56*sin(g.phase*0.62)+1.65*orbit.x,height,0.68*m.travel+1.65*orbit.y);
    let xy=rotate(uv,0.16*sin(g.phase*0.43));
    let yz=rotate(vec2f(xy.y,0.73),-0.07-0.22*sin(0.67*g.phase));
    let xz=rotate(vec2f(xy.x,yz.y),yaw);
    let ray=normalize(vec3f(xz.x,yz.x,xz.y));
    let sun=normalize(vec3f(0.35+0.55*sin(g.phase*0.17),0.11+0.33*m.shape.z,0.95));
    let limit=select(47.,min(47.,-eye.y/ray.y),ray.y<0.);
    let hit=trace(eye,ray,limit,g);
    var color=radiance(eye,ray,sun,hit,g,m,limit);
    if ray.y<0. && hit.x>=limit && limit<47. {
        let pos=eye+limit*ray;
        let surface=pos.xz*vec2f(2.3,8.)+vec2f(0.32,-0.55)*m.travel;
        let wind=mist(surface);
        let ripple=vec2f(wind-0.5,noise(surface*1.9)-0.5);
        let n=normalize(vec3f(ripple.x*0.16,1.,ripple.y*(0.13+0.14*m.levels.x)));
        let bounce=reflect(ray,n);
        let reflected=trace(pos,bounce,28.,g);
        let pool=radiance(pos,bounce,sun,reflected,g,m,28.);
        let fresnel=pow(1.-abs(dot(n,ray)),4.);
        color=mix(vec3f(0.002,0.006,0.011),pool,0.42+0.55*fresnel);
        color+=vec3f(0.002,0.008,0.011)*wind;
        color=mix(color,sky(ray,sun,m),smoothstep(8.,47.,limit));
    }
    let exposure=max(color*0.92-0.008,vec3f(0.));
    return clamp((exposure*(2.51*exposure+0.03))/(exposure*(2.43*exposure+0.59)+0.14),vec3f(0.),vec3f(1.));
}
