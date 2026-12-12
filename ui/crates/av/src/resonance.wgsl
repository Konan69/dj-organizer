const TAU = 6.283185307;
const PI = 3.141592654;

fn rotate(v:vec2f,a:f32)->vec2f {
    let c=cos(a);
    let s=sin(a);
    return vec2f(c*v.x-s*v.y,s*v.x+c*v.y);
}

fn hash(p:vec2f)->f32 {
    let cell=vec2i(p);
    var n=bitcast<u32>(cell.x)*1597334677u+bitcast<u32>(cell.y)*3812015801u;
    n=(n^(n>>16u))*2246822519u;
    n=(n^(n>>13u))*3266489917u;
    return f32(n^(n>>16u))*2.32830644e-10;
}

fn noise(p:vec2f)->f32 {
    let i=floor(p);
    let f=fract(p);
    let u=f*f*(3.-2.*f);
    let a=mix(hash(i),hash(i+vec2f(1.,0.)),u.x);
    let b=mix(hash(i+vec2f(0.,1.)),hash(i+1.),u.x);
    return mix(a,b,u.y);
}

fn vapour(x:vec2f)->f32 {
    var p=x;
    var sum=0.;
    var weight=0.53;
    for (var i=0;i<5;i++) {
        sum+=weight*noise(p);
        p=mat2x2f(1.68,1.27,-1.27,1.68)*p+4.1;
        weight*=0.49;
    }
    return sum;
}

struct Music {
    flow:f32,
    beat:f32,
    drums:vec4f,
    voices:vec4f,
    arc:vec4f,
    form:vec4f,
    pose:vec4f,
    shape:vec4f,
    sweep:f32,
    memory:f32,
    focus:vec4f,
    signature:vec4f,
}

fn music(w:f32)->Music {
    let a=stage.decks[0];
    let b=stage.decks[1];
    let l=stage.direction[0];
    let r=stage.direction[1];
    let p=stage.parts[0];
    let q=stage.parts[1];
    let pulse=mix(exp(-fract(a.clock.y)*8.),exp(-fract(b.clock.y)*8.),w);
    return Music(stage.view.w,pulse,mix(p.drums,q.drums,w),mix(p.voices,q.voices,w),
        mix(p.arc,q.arc,w),mix(mix(l.previous,l.next,l.motion.x),mix(r.previous,r.next,r.motion.x),w),
        mix(l.motion,r.motion,w),mix(a.shape,b.shape,w),
        mix(a.mixer.y,b.mixer.y,w),mix(a.change.y,b.change.y,w),mix(p.focus,q.focus,w),mix(p.identity,q.identity,w));
}

fn pigment(m:Music,offset:f32)->vec3f {
    let axis=m.signature.xy;
    let angle=atan2(axis.y,axis.x+0.00001)/TAU;
    let slider=0.33*(m.signature.z-m.signature.w)+0.097*m.sweep;
    return hue(angle+offset+slider)+0.008;
}

// The distance a disturbance has travelled selects its source sample.
fn echoAt(age:f32)->vec4f {
    let t=clamp(age*50.,0.,62.999);
    let k=u32(t);
    return min(vec4f(1.),mix(stage.attacks[k],stage.attacks[k+1u],fract(t)));
}

struct Vista {
    sun:vec3f,
    horizon:vec3f,
    zenith:vec3f,
    light:vec3f,
    shadow:vec3f,
    winding:f32,
}

fn colours(m:Music)->Vista {
    let late=smoothstep(0.18,0.91,m.arc.x+0.63*m.arc.y+0.25*m.memory);
    let sun=normalize(vec3f(-0.21+0.12*sin(m.flow*0.13),0.22-0.046*late,1.));
    let horizon=mix(vec3f(1.13,0.56,0.29),vec3f(0.49,0.035,0.09),late);
    let zenith=mix(vec3f(0.015,0.109,0.36),vec3f(0.004,0.001,0.031),late);
    let light=mix(vec3f(2.2,1.48,0.82),vec3f(2.,0.15,0.045),late);
    let shadow=mix(vec3f(0.004,0.022,0.052),vec3f(0.001,0.002,0.021),late);
    let tint=pigment(m,0.45);
    let salt=pigment(m,0.79);
    let mixRate=0.97*smoothstep(0.025,0.31,abs(m.signature.y)+0.17*abs(m.signature.z-m.signature.w)+0.71*max(0.,-m.signature.x));
    return Vista(sun,mix(horizon,0.67*salt+0.23*tint+0.075,mixRate),
        mix(zenith,0.24*tint+0.012,mixRate),mix(light,1.9*salt+0.74,mixRate),
        mix(shadow,tint*0.053,mixRate),m.flow);
}

fn sky(rd:vec3f,v:Vista)->vec3f {
    let h=abs(rd.y);
    let column=1.-smoothstep(0.,0.18,h);
    let cloudUV=rd.xz/(h+0.078)*0.67+vec2f(0.,v.winding*0.069);
    let front=vapour(cloudUV);
    let shade=vapour(cloudUV+v.sun.xz*0.09);
    let density=smoothstep(0.38,0.78,front);
    let tau=exp(-5.*h);
    let d=length(rd-v.sun);
    let glare=0.24*exp(-4.5*d)+0.8*exp(-19.*d);
    let vault=mix(v.zenith,v.horizon,tau);
    let smoke=mix(v.shadow*1.2+vault*0.32,v.light*0.69,clamp(0.63+4.*(front-shade)-density*0.49,0.,1.));
    var result=mix(vault,smoke,density)+glare*v.light;
    return mix(result,v.horizon*0.7,0.59*column)+v.light*4.*(1.-smoothstep(0.061,0.063,d))*(1.-density*0.95);
}

fn volume(p:vec3f)->f32 {
    let i=floor(p);
    let f=fract(p);
    let u=f*f*(3.-2.*f);
    let plane=i.xy+vec2f(37.,83.)*i.z;
    let p0=mix(hash(plane),hash(plane+vec2f(1.,0.)),u.x);
    let p1=mix(hash(plane+vec2f(0.,1.)),hash(plane+1.),u.x);
    let hi=plane+vec2f(37.,83.);
    let q0=mix(hash(hi),hash(hi+vec2f(1.,0.)),u.x);
    let q1=mix(hash(hi+vec2f(0.,1.)),hash(hi+1.),u.x);
    return mix(mix(p0,p1,u.y),mix(q0,q1,u.y),u.z);
}

fn cloud(p:vec3f)->f32 {
    var q=p*vec3f(0.39,0.72,0.37);
    var a=0.56;
    var f=0.;
    for(var i=0;i<4;i++){
        f+=volume(q)*a;
        a*=0.51;
        q=2.13*q.yzx+vec3f(1.11,7.41,3.17);
    }
    return f-0.503-0.194*abs(p.y-1.4);
}

fn weather(ro:vec3f,rd:vec3f,v:Vista)->vec3f {
    let d=length(rd-v.sun);
    let h=max(0.,rd.y);
    let upper=mix(v.zenith,v.horizon,0.74*exp(-5.*h));
    let fire=pow(max(0.,dot(rd,v.sun)),23.);
    let glare=fire*(0.37+0.22/(0.1+d));
    let sun=(1.-smoothstep(0.052,0.055,d))*6.;
    let clear=upper+v.light*(sun+glare);
    if h<0.012 {return clear;}
    let advance=0.109/h;
    let entry=vec3f(ro.x*0.18,0.18*ro.y-2.1,ro.z*0.23)+rd*(2.1-0.18*ro.y)/h;
    let lit=v.light*(0.49+0.68*fire);
    var cover=1.;
    var rgb=vec3f(0.);
    var p=entry+rd*advance*hash(floor(rd.xy*stage.view.xy));
    for(var i=0;i<27;i++) {
        let density=cloud(p);
        if density>0. {
            let occluded=cloud(p+v.sun*0.36);
            let edge=clamp(0.41+(density-occluded)*4.15,0.,1.);
            let reflectance=mix(mix(v.zenith*0.77,v.shadow*1.52,smoothstep(0.,0.18,density)),lit,edge);
            let alpha=1.-exp(-min(1.4,advance)*density*8.9);
            rgb+=cover*alpha*reflectance;
            cover*=1.-alpha;
        }
        if cover<0.015 {break;}
        p+=rd*advance;
    }
    return mix(clear,rgb+cover*clear,smoothstep(0.018,0.18,h));
}

fn canyon(z:f32)->f32 {
    return 2.7*sin(0.153*z)+0.8*sin(z*0.47);
}

fn crest(p:vec2f)->f32 {
    let slope=smoothstep(2.2,11.,abs(p.x-canyon(p.y)));
    let cliff=p*vec2f(0.16,0.11);

    var grid=cliff;
    var amp=1.;
    var amt=0.;
    for(var i=0;i<6;i++) {
        let sampleHeight=noise(grid);
        let fold=1.-abs(2.*sampleHeight-1.);
        amt+=amp*fold*fold;
        amp*=0.52;
        grid=mat2x2f(1.71,1.31,-1.31,1.71)*grid+8.3;
    }
    let mass=0.3+noise(cliff*0.49);
    return mix(-1.25,(2.8+2.6*amt)*mass,slope)-0.6;
}

fn plain(ro:vec3f,rd:vec3f,m:Music,v:Vista)->vec4f {
    var t=0.11;
    let water=min(115.,ro.y/max(0.00001,-rd.y));
    var hit=0.;
    var previous=0.;
    for(var i=0;i<96;i++){
        let p=ro+rd*t;
        hit=crest(p.xz);
        let d=p.y-hit;
        if d<0. {
            var lo=previous;
            var hi=t;
            for(var j=0;j<5;j++){
                let mid=(lo+hi)*0.5;
                let q=ro+mid*rd;
                if q.y>crest(q.xz) {lo=mid;} else {hi=mid;}
            }
            t=hi;
            hit=crest((ro+rd*t).xz);
            break;
        }
        if d<0.001*t || t>=water || (p.y>10. && rd.y>0.) { break; }
        previous=t;
        t=min(water,t+max(0.015,0.32*d));
    }
    let p=ro+rd*t;
    // The volumetric layer is visible only beyond the fog or above the ridge.
    var atmosphere=vec3f(0.);
    if t>40. || (p.y>10. && rd.y>0.) {atmosphere=weather(ro,rd,v);}
    let fog=mix(v.horizon*0.47,v.zenith,0.56)+v.light*(0.49*exp(-4.*length(rd-v.sun)));
    if t>110. || (p.y>10. && rd.y>0.) {return vec4f(atmosphere,115.);}
    if t<water && p.y-hit>0.001*t {return vec4f(mix(fog,atmosphere,smoothstep(40.,88.,t)),t);}
    let flow=m.flow;
    let normalStep=max(0.005,0.001*t);
    let e=vec2f(normalStep,0.);
    var surface:vec3f;
    if hit>0. && t<water {
        let n=normalize(vec3f(crest(p.xz-e)-crest(p.xz+e),normalStep*2.,crest(p.xz-e.yx)-crest(p.xz+e.yx)));
        let irradiance=max(0.,dot(n,v.sun));
        let rock=noise(p.xz*37.);
        let snow=smoothstep(3.5,6.1,hit+0.7*n.y+rock);
        let ice=mix(v.shadow,vec3f(0.52,0.67,0.96),snow*pow(max(n.y,0.),2.));
        let occlusion=smoothstep(-0.45,0.5,hit+0.5-crest(p.xz+v.sun.xz*0.91));
        surface=ice*(0.18+0.46*n.y+v.light*occlusion*(irradiance*2.1+0.24*rock));
        surface+=v.light*occlusion*pow(max(0.,dot(n,normalize(v.sun-rd))),9.)*(0.04+0.31*snow);
    } else {
        let st=p.xz*vec2f(4.2,17.)+vec2f(flow*0.41,flow*2.3);
        let wave=vapour(st*0.43)-0.5;
        let spread=length(p.xz-vec2f(ro.x,ro.z+4.2));
        let wake=echoAt(0.11*spread);
        let choppy=sin(22.*spread-flow*9.)*exp(-abs(p.x-ro.x)*0.8);
        let n=normalize(vec3f(0.12*(noise(st*0.32)-0.5),1.,wave*0.36+0.065*choppy*m.voices.x+0.31*wake.x-0.14*wake.y));
        let mirrored=reflect(rd,n);
        let fresnel=pow(clamp(1.+dot(rd,n),0.,1.),4.);
        let h=sky(mirrored,v)*mix(0.14,1.,smoothstep(0.0,0.38,mirrored.y+0.28-abs(mirrored.x)));
        let spec=pow(max(0.,dot(mirrored,v.sun)),290.);
        surface=mix(v.shadow*0.32,h,0.18+0.59*fresnel)+v.light*(spec*4.+0.19*wake.y*wake.y);
    }
    return vec4f(mix(mix(surface,fog,1.-exp(-0.031*t)),atmosphere,smoothstep(42.,100.,t)),t);
}

// A folded shell. The vanes share the same hinge even as the chord opens.
struct Shell {
    axis:vec3f,
    tilt:f32,
    open:f32,
    stride:f32,
    breath:f32,
    serration:f32,
    spark:f32,
    shift:f32,
}

fn anatomy(m:Music,ro:vec3f)->Shell {
    let flow=m.flow;
    let span=clamp(0.05+0.53*m.voices.y+0.52*m.drums.y+0.44*m.voices.z+0.19*m.beat+0.38*echoAt(0.).x,0.,1.);
    let yaw=0.51*sin(0.61*flow)+0.6*m.sweep;
    let forward=4.08+1.91*sin(0.52*flow-1.1)-1.4*m.arc.y+0.82*m.signature.x;
    let center=ro+vec3f(0.88*sin(0.46*flow),1.13-ro.y*0.55+0.16*m.voices.x+0.17*sin(1.7*flow),max(1.65,forward));
    return Shell(center,yaw,span,0.51*m.form.w+0.21*sin(flow*1.4),m.voices.x,
        (m.form.x-2.)/9.,m.drums.z+0.45*m.beat,flow);
}

fn body(local:vec3f,b:Shell)->vec2f {
    let twist=rotate(local.xz,b.tilt);
    let q=vec3f(abs(twist.x),local.y,twist.y);
    let stem=vec3f(q.x*1.31,q.y,q.z*1.2);
    let ring=length(vec2f(length(stem.xy)-0.28,stem.z))-0.087;
    var res=vec2f(ring/1.6,1.);
    let crown=smoothstep(0.32,0.86,b.serration*0.56+b.open*0.44);
    let joint=q-vec3f(0.15-crown*0.12,0.,0.);
    let radial=length(joint.xy);
    let angle=atan2(joint.y,max(0.00001,joint.x));
    let fan=mix(0.071+0.18*b.open,PI/10.,crown);
    let bend=(0.21*sin(3.9*radial+b.shift*1.4)+b.stride*radial*0.38)*(1.-crown);
    let sector=clamp(round((angle-bend)/fan),-4.,4.);
    let vane=rotate(joint.xy,-(sector*fan+bend));
    let h=mix(1.46-0.06*sector*sector+0.25*cos(1.8*sector+b.shift),1.04+0.21*cos(3.14*sector),crown)*(0.74+0.51*b.open);
    let r=clamp(vane.x/h,0.,1.35);
    let bulge=0.12+0.88*sqrt(max(0.,1.-(r*2.-1.)*(r*2.-1.)));
    let curl=(0.27*cos(sector*1.27+b.shift*0.72)+0.4*r*r-b.breath*0.58*r)*(1.-0.66*crown);
    let plate=vec3f(vane.x-0.5*h,rotate(vec2f(vane.y,joint.z-curl),b.open*2.*r+sector*0.31));
    let ribs=abs(fract((r+0.14*vane.y)*9.)-0.5);
    let bevel=0.046+0.14*b.open;
    let slot=0.015*pow(abs(sin(r*21.+b.shift)),2.);
    let w=vec2f(bevel*bulge*max(0.21,1.-0.45*r),0.069*bulge)+slot;
    let d=max(abs(plate.x)-0.5*h,(length(plate.yz/w)-1.)*min(w.x,w.y));
    if d*0.52<res.x {res=vec2f(d*0.52,2.+ribs);}
    let seed=length(vec3f(vane.x-h-0.078,vane.y,joint.z-curl))-0.038-0.028*b.spark;
    if seed*0.62<res.x {res=vec2f(seed*0.62,4.);}
    let bead=length(vec3f(vane.x-h-0.29,vane.y,joint.z-curl))-0.071;
    if bead*0.63<res.x {res=vec2f(bead*0.63,1.);}
    let inner=rotate(q.yz,0.76*b.shift);
    let stone=dot(abs(vec3f(q.x*1.23,inner.x*0.66,inner.y)),vec3f(0.577))-0.074-0.022*b.breath;
    if stone<res.x {res=vec2f(stone,0.);}
    return res;
}

fn insect(ro:vec3f,rd:vec3f,b:Shell,v:Vista)->vec4f {
    let rel=ro-b.axis;
    let h=dot(rel,rd);
    let delta=h*h-dot(rel,rel)+5.4;
    if delta<0. || h>0. {return vec4f(0.);}
    var t=max(0.03,-h-sqrt(delta));
    var a=vec2f(0.);
    for(var i=0;i<81;i++) {
        a=body(rel+t*rd,b);
        if a.x<0.00085*t || t> -h+2.32 {break;}
        t+=min(a.x,0.23);
    }
    if a.x>0.00085*t || (t+h)>2.32 {return vec4f(0.);}
    let p=rel+t*rd;
    let e=vec2f(0.00095,-0.00095)*t;
    let n=normalize(e.xyy*body(p+e.xyy,b).x+
                    e.yyx*body(p+e.yyx,b).x+
                    e.yxy*body(p+e.yxy,b).x+
                    e.xxx*body(p+e.xxx,b).x);
    let r=reflect(rd,n);
    let f=pow(1.-min(1.,abs(dot(n,rd))),3.);
    let edge=pow(max(0.,1.-abs(r.y)),20.);
    let spec=pow(max(0.,dot(r,normalize(vec3f(0.,0.64,-1.)))),18.);
    let chrome=sky(r,v)*(0.17+0.82*f);
    let enamel=vec3f(0.005,0.003,0.012);
    let trim=vec3f(1.,0.57,0.22);
    let lines=select(0.,1.,a.y>2.348 && a.y<2.44);
    let wave=echoAt(0.168*length(p));
    let caustic=1.7*wave.y+0.71*wave.z;
    let light=vec3f(0.21,0.94,1.36)*(0.17+b.spark+0.66*caustic);
    let shell=enamel+chrome*0.38+trim*(spec*0.52+edge)*0.87+lines*(0.16+2.63*caustic)*light;
    return vec4f(select(shell,light*3.8,a.y<0.5 || a.y>3.),t);
}

struct Flight {
    eye:vec3f,
    bank:f32,
    tilt:f32,
}

fn flight(m:Music)->Flight {
    let lift=smoothstep(-0.42,0.98,cos(m.flow*0.53+3.1*m.arc.w));
    let distance=m.flow*(1.48+1.58*m.signature.z);
    let ro=vec3f(canyon(distance),0.53+lift*4.6,distance);
    return Flight(ro,0.23*sin(m.flow*0.67)+0.14*m.sweep,0.47*lift-0.23);
}

fn valley(point:vec2f,m:Music)->vec3f {
    let v=colours(m);
    let path=flight(m);
    let ro=path.eye;
    let ray=normalize(vec3f(rotate(point,path.bank),0.71));
    let tilt=rotate(ray.yz,path.tilt);
    let turn=rotate(vec2f(ray.x,tilt.y),-stage.view.z);
    let rd=vec3f(turn.x,tilt.x,turn.y);
    let b=anatomy(m,ro);
    var specimen=vec4f(0.);
    if m.focus.x>0.38 {specimen=insect(ro,rd,b,v);}
    let base=plain(ro,rd,m,v);
    var setting=base.rgb;
    let bodyWeight=1.-smoothstep(0.23,0.62,1.-m.focus.x);
    if bodyWeight>0. && rd.y<0. && abs(ro.y+base.a*rd.y)<0.008 {
        let reflected=normalize(vec3f(rd.x,-rd.y+0.068*(vapour(point*vec2f(5.,107.)+m.flow)-0.5),rd.z));
        let under=insect(vec3f(ro.x,-ro.y,ro.z),reflected,b,v);
        if under.a>0. {setting=mix(setting,under.rgb,bodyWeight*0.67);}
    }
    let ghost=exp(-10.*length(rd-v.sun))*vec3f(0.51,0.24,0.08);
    let present=specimen.a>0. && specimen.a<base.a;
    var material=mix(setting,specimen.rgb,select(0.,bodyWeight,present));
    if m.focus.x>0.29 {
        let uv=point*vec2f(stage.view.y/stage.view.x,-1.)+0.5;
        let rays=textureSampleLevel(exposure,lens,uv,0.);
        let depth=rays.a/max(0.000001,dot(rays.rgb,vec3f(1.)))*length(vec3f(point,0.71))/0.71;
        let visible=select(1.,1.-bodyWeight,present && specimen.a<depth);
        material+=rays.rgb*visible*smoothstep(0.29,0.62,m.focus.x)*select(0.,6.8,depth<base.a);
    }
    let film=(material+ghost)*pow(max(0.,1.-0.5*dot(point,point)),1.5);
    return pow(1.-exp(-film*1.73),vec3f(1.27));
}

struct Forge {
    a:vec2f,
    b:vec2f,
    advance:f32,
    gate:f32,
    plate:f32,
    twist:f32,
    ridge:f32,
    lanes:f32,
    returnShape:f32,
    turn:vec2f,
}
fn turn(a:f32)->vec2f{return vec2f(cos(a),sin(a));}
fn spin(p:vec2f,r:vec2f)->vec2f{return vec2f(dot(p,vec2f(r.x,-r.y)),dot(p,r.yx));}
fn forge(m:Music,arrival:f32)->Forge {
    let flow=m.flow;
    let t=0.21*flow+0.74*m.shape.z;
    let memory=smoothstep(0.71,0.96,m.memory);
    let a=turn(0.069*sin(t)+m.voices.x*0.053);
    let b=turn(0.12*sin(0.63*t)+0.055*m.form.w);
    return Forge(a,b,flow*2.43,1.48+0.19*m.voices.x+1.65*m.arc.z+16.*(1.-arrival)*(1.-arrival),
      smoothstep(0.28,0.67,m.shape.z),0.78*sin(t*0.87)+m.sweep*0.1,0.71+0.23*m.drums.x,
      2.+round(m.signature.z*5.+m.shape.z*3.),memory,turn(0.28*flow));
}
fn foundry(x:vec3f,s:Forge)->vec4f {
    let heading=atan2(x.y,abs(x.x)+0.00001);
    let sector=PI/s.lanes;
    let slice=sector*round(heading/sector);
    let uv=rotate(vec2f(abs(x.x),x.y),-slice);
    let z=x.z+s.advance;
    let local=x-vec3f(0.,0.,5.3+1.77*s.twist);
    let pivot=spin(local.xz,s.turn);
    let orbital=vec3f(pivot.x,spin(vec2f(local.y,pivot.y),s.b));
    let q=mix(vec3f(uv.x+0.53,abs(uv.y)*1.61+0.72,z),orbital*1.27+vec3f(3.4,0.62,2.),s.returnShape);
    let cell=6.8;
    var p=vec4f(abs(fract(q/(2.*cell)+0.5)-0.5)*2.,s.twist);
    var scale=1.;
    var seam=0.;
    for(var i=0;i<4;i++) {
        p=abs(p);
        p=vec4f(max(p.x,p.y),min(p.x,p.y),max(p.z,p.w),min(p.z,p.w));
        p=vec4f(max(p.xy,p.zw),min(p.xy,p.zw));
        p=vec4f(p.x,max(p.y,p.z),min(p.y,p.z),p.w);
        p=vec4f(spin(p.xy,s.a),spin(p.zw,s.b));
        p=p*3.-vec4f(2.,1.94,1.95,1.9);
        p=vec4f(p.xy,select(p.zw,p.zw+vec2f(1.95,1.9),p.zw<vec2f(-0.975,-0.95)));
        scale*=3.;
        if i==1 {seam=abs(1.-min(max(abs(p.x),abs(p.y)),max(abs(p.z),abs(p.w))));}
    }
    let b=abs(p)-vec4f(0.93,0.92,s.ridge,0.95);
    let panel=length(max(b,vec4f(0.)))+min(max(max(b.x,b.y),max(b.z,b.w)),0.);
    let rail=abs(max(min(b.x,b.y),max(min(b.y,b.z),min(b.x,b.z))));
    let axis=mix(max(abs(x.y),abs(x.x)),abs(x.y)+0.16*abs(x.x),s.plate);
    let floating=sin(x.y*1.52+0.31*z)*sin(1.21*x.x)+0.74*cos(z*0.93);
    let window=0.83*smoothstep(1.6,3.4,s.gate);
    let clearance=s.gate-axis+0.76*floating+window*(1.03*x.y+2.4*sin(0.38*x.z));
    let wing=vec3f(abs(orbital.x),abs(orbital.y),orbital.z);
    let c=spin(wing.xy,s.a);
    let pitch=fract(c.x/2.7+0.5)-0.5;
    let height=c.y-0.44*c.x+0.83*sin(1.6*c.x+1.1*s.twist);
    let blade=max(abs(height)-0.57,abs(wing.z+0.45*height)-0.83);
    let slab=max(0.27-abs(pitch),abs(wing.z)-1.32);
    let form=max(max(min(blade,slab),1.12-length(wing.xy)),1.07-length(x));
    let d=max(panel*cell/scale,mix(clearance*0.62,form,s.returnShape));
    return vec4f(d*0.65,rail,seam,p.z);
}
fn city(ro:vec3f,rd:vec3f,m:Music,arrival:f32)->vec4f {
    let f=forge(m,arrival);
    let tint=1.48*pigment(m,0.665+0.083*m.memory)+0.012;
    let accent=1.66*pigment(m,0.97+0.13*m.memory)+0.004;
    var glow=vec3f(0.);
    var t=0.06;
    var h=vec4f(0.);
    for(var i=0;i<76;i++) {
        h=foundry(ro+t*rd,f);
        if h.x<0.00098*t || t>36. {break;}
        glow+=exp(-26.*abs(h.x)-0.094*t)*(0.0018*tint+0.058*accent*exp(-18.*h.z));
        t+=h.x*0.93;
    }
    let pos=ro+t*rd;
    let haze=1.-exp(-0.119*t);
    let fog=(tint*(0.003+0.017*m.beat)+0.018*accent)*exp(-0.04*t);
    if h.x>=0.00098*t || t>36. {
        let voidLight=tint*0.16*exp(-6.*abs(rd.y));
        return vec4f(glow+fog+f.returnShape*voidLight,(1.-f.returnShape)*smoothstep(0.65,0.96,arrival));
    }
    let e=vec2f(0.00081,-0.00081)*t;
    let n=normalize(e.xyy*foundry(pos+e.xyy,f).x+
                    e.yyx*foundry(pos+e.yyx,f).x+
                    e.yxy*foundry(pos+e.yxy,f).x+
                    e.xxx*foundry(pos+e.xxx,f).x);
    let other=reflect(rd,n);
    let crown=pow(max(0.,dot(other,normalize(vec3f(-0.7,0.41,-0.53)))),15.);
    let rim=pow(clamp(1.-abs(dot(n,rd)),0.,1.),4.);
    let line=1.-smoothstep(0.018,0.095+0.033*t,h.y);
    let band=0.5+0.5*cos(1.57*(pos.z+f.advance)-m.flow*5.+0.7*length(pos.xy));
    let sweep=echoAt(0.048*t+0.024*abs(pos.y));
    let rush=0.52*pow(band,9.)+1.76*sweep.x+0.74*sweep.y;
    let windows=pow(max(0.,sin(h.w*7.)),12.);
    let inward=max(0.,dot(n,normalize(vec3f(-pos.xy,-0.78))));
    let occlusion=clamp(foundry(pos+0.13*n,f).x/0.13,0.08,1.);
    let glass=pow(max(0.,1.-abs(other.y)),11.)*(0.02+0.08*m.voices.x);
    let surface=(0.025*tint*inward+0.092*accent*rim+crown+glass)*occlusion;
    let wiring=mix(tint,accent,smoothstep(0.018,0.28,h.z))*line*(0.026+1.25*rush+0.23*m.drums.z);
    let buried=exp(-26.*h.z);
    let lamps=tint*(rush+0.01)*windows*0.33+buried*(tint+0.19)*(1.03+3.18*sweep.y);
    let light=mix(surface+wiring+lamps,fog,haze)+glow;
    let visible=1.-smoothstep(0.5+22.*arrival,4.6+32.*arrival,t);
    return vec4f(light,max(visible,smoothstep(0.66,0.97,arrival)));
}

fn vault(point:vec2f,m:Music,arrival:f32)->vec3f {
    let p=m.flow*0.29;
    let ro=vec3f(sin(p)*0.31,cos(p*1.21)*0.24,0.);
    let ray=normalize(vec3f(rotate(point,0.36*sin(p)+m.sweep),0.66-0.19*m.arc.z-0.087*echoAt(0.).x));
    let turn=rotate(ray.xz,-stage.view.z+arrival*(0.71+0.77*sin(p*0.46)+0.5*m.signature.y)*(1.-smoothstep(0.71,0.96,m.memory)));
    let rd=vec3f(turn.x,ray.y,turn.y);
    let film=city(ro,rd,m,arrival);
    var under=vec3f(0.);
    if film.a<0.999 {
        under=valley(point,m);
        if arrival>0.999 {under=under*0.67+0.42*film.rgb;}
    }
    return mix(under,pow(1.-exp(-film.rgb*1.9),vec3f(1.26)),film.a);
}
struct Melt {
    drift:f32,
    crest:f32,
    pinch:f32,
    note:f32,
    scale:f32,
    yaw:f32,
    angle:f32,
    tension:f32,
    teeth:f32,
    depth:f32,
    separation:f32,
    lattice:f32,
}

fn melt(m:Music)->Melt {
    return Melt(m.flow*1.04,m.voices.x,m.voices.y,
        m.form.y,m.form.x,0.31*m.flow+0.45*m.sweep,
        0.28*sin(0.77*m.flow)+0.27*m.form.w,m.voices.z,2.+round(8.*m.signature.z),m.signature.w,smoothstep(0.76,0.96,m.memory),smoothstep(0.29,0.64,m.pose.z));
}

// Unroll the surface along a torsion axis as the balance of overtones changes.
fn ribbon(p:vec3f,g:Melt,neck:f32,bow:f32)->f32 {
    let span=abs(p.y-bow);
    let warp=p.z-0.31*sin(5.4*p.x+g.drift*0.31)*sin(2.9*p.y-g.drift);
    let f=abs(fract(2.69*span+0.5)-0.5);
    let body=abs(warp)-0.042-g.crest*0.04;
    return max(max(body,(0.081-f)*0.21),span-neck-0.31);
}

fn pool(world:vec3f,g:Melt)->vec3f {
    let l=rotate(world.xz,g.yaw);
    let p=vec3f(l.x,rotate(vec2f(world.y,l.y),g.angle));
    let r=length(p.xz);
    let h=acos(clamp(p.z/max(0.00001,r),-1.,1.));
    let wave=sin(h*g.teeth+1.4*sin(h*2.)*g.scale*0.09+g.drift*0.82+0.75*sin(r*4.1));
    let petal=cos(3.*h+g.drift*0.4+0.28*g.note);
    let core=0.51+0.38*g.depth+0.23*wave+0.14*petal+0.23*g.crest;
    let flute=sin(r*11.+3.*wave-g.drift*2.);
    let height=p.y-0.38*wave-0.17*petal+flute*0.029;
    let shell=length(vec2f(r-core,height))-(0.24+0.12*petal+0.12*g.pinch);
    let cape=abs(height-0.68*sin(3.5*r-g.drift*1.1)-0.16*flute)-0.045;
    let radius=1.25+0.23*wave+0.57*g.tension+0.21*petal;
    let reach=max(abs(r-radius)-0.26-0.18*g.crest,cape);
    let crest=abs(sin(6.*h+0.67*g.drift+0.84*r));
    let blades=(crest-0.43-0.14*g.crest)*0.31;
    let veil=max(reach,blades-0.31*(1.-g.separation));
    let thickness=0.16;
    let delta=max(thickness-abs(shell-veil),0.);
    let d=min(shell,veil)-0.25*delta*delta/thickness;
    let string=abs(r-0.29-0.066*sin(7.*p.y+g.drift*1.1+h*2.));
    let cage=max(string-0.035,abs(p.y)-0.82+0.17*wave);
    let metric=mix(0.126,0.51,smoothstep(0.0,0.72,min(d,cage)));
    let pieces=max(min(d,cage),blades-0.174-pow(1.-g.separation,2.));
    if g.lattice==0. {return vec3f(pieces*metric,flute,wave);}
    let twist=rotate(world.yz-vec2f(0.17,0.),g.drift*0.48+0.88*world.x);
    let split=vec3f(world.x,twist.x,twist.y);
    let neck=0.31+0.29*g.pinch;
    let bow=1.15*sin(2.1*split.x+0.61*g.drift)+0.31*cos(g.drift-split.x*g.teeth);
    let sheet=max(ribbon(split,g,neck,bow),length(world)-2.97);
    let inner=pieces+0.63*pow(g.lattice,4.);
    let outer=sheet+0.34*pow(1.-g.lattice,4.);
    let join=0.03+0.11*g.lattice*(1.-g.lattice);
    let amount=clamp(0.5+0.5*(inner-outer)/join,0.,1.);
    let skin=mix(inner,outer,amount)-amount*(1.-amount)*join;
    return vec3f(skin*mix(metric,0.15,amount),flute,wave);
}

fn stripLight(r:vec3f,m:Music)->vec3f {
    let az=atan2(r.z,r.x+0.00001);
    let elevation=r.y+0.12*cos(az*3.+m.flow*0.45);
    let zinc=2.54*pigment(m,0.68)+0.002;
    let dye=2.47*pigment(m,0.92)+0.001;
    let blade=exp(-112.*abs(elevation+0.37))+exp(-65.*abs(elevation-0.31));
    let diff=smoothstep(-0.36,0.32,sin(az*3.+m.flow*0.62));
    let window=exp(-28.*abs(0.87-r.y));
    let bands=max(0.,sin(elevation*13.+az*3.));
    let edge=pow(bands,5.);
    let coat=mix(zinc,dye,diff);
    return coat*(0.003+0.85*edge)+vec3f(0.88,0.86,1.25)*(blade*0.73+window*1.2);
}

// A common camera and waterline keep the two decks in the same space.
// Each deck retains its own timbre, surface and phase up to the handoff.
struct Confluence {
    a:Melt,
    b:Melt,
    w:f32,
    axis:vec3f,
}

fn streams(m:Music)->Confluence {
    let l=stage.decks[0].mixer.x;
    let r=stage.decks[1].mixer.x;
    let w=r/max(0.00001,l+r);
    let axis=vec3f(1.65+0.64*m.voices.x+0.59*sin(0.84*m.flow),0.62*sin(m.flow*0.91),1.16*sin(m.flow*0.73));
    return Confluence(melt(music(0.)),melt(music(1.)),w,axis);
}

fn confluence(p:vec3f,s:Confluence)->vec4f {
    if s.w<0.001 {return vec4f(pool(p,s.a),0.);}
    if s.w>0.999 {return vec4f(pool(p,s.b),1.);}
    let ra=sqrt(1.-s.w);
    let rb=sqrt(s.w);
    let a=pool((p+s.axis*s.w)/ra,s.a);
    let b=pool((p-s.axis*(1.-s.w))/rb,s.b);
    let da=a.x*ra;
    let db=b.x*rb;
    let bridge=0.054*ra*rb;
    let blend=clamp(0.5+0.5*(da-db)/bridge,0.,1.);
    let dist=mix(da,db,blend)-bridge*blend*(1.-blend);
    return vec4f(dist,mix(a.yz,b.yz,blend),blend);
}

fn lacquer(ro:vec3f,rd:vec3f,m:Music)->vec4f {
    let s=streams(m);
    let b=dot(ro,rd);
    let distance=length(s.axis);
    let reach=max(3.16,max(distance*s.w+3.*sqrt(1.-s.w),distance*(1.-s.w)+3.*sqrt(s.w)));
    let disc=b*b-dot(ro,ro)+reach*reach;
    if disc<0. || b>reach {return vec4f(0.);}
    var dist=max(0.035,-b-sqrt(disc));
    var h=vec4f(0.);
    for (var i=0;i<134;i++) {
        h=confluence(ro+rd*dist,s);
        if h.x<dist*0.00065 || dist> -b+reach {break;}
        dist+=h.x;
    }
    if h.x>=dist*0.00065 || dist> -b+reach {return vec4f(0.);}
    let p=ro+dist*rd;
    let e=vec2f(0.001,-0.001)*dist;
    let n=normalize(e.xyy*confluence(p+e.xyy,s).x+
                    e.yyx*confluence(p+e.yyx,s).x+
                    e.yxy*confluence(p+e.yxy,s).x+
                    e.xxx*confluence(p+e.xxx,s).x);
    let r=reflect(rd,n);
    let normal=clamp(-dot(n,rd),0.,1.);
    let fresnel=pow(1.-normal,3.);
    let material=music(h.w);
    let g=melt(material);
    let sheen=0.5+0.5*cos(vec3f(0.,1.5,3.7)+14.*fresnel+2.*h.y+g.drift);
    let ao=clamp(confluence(p+n*0.13,s).x/0.023,0.05,1.);
    let vein=pow(max(0.,cos(13.*length(p)+2.*h.z-g.drift*4.)),24.);
    let gloss=stripLight(r,material)*(0.41+fresnel*0.73)*(0.46+0.86*sheen);
    let ring=echoAt(length(p)*0.146);
    let pearl=(0.13+1.7*pigment(m,0.65))*vein*(0.08+2.2*ring.z+2.4*ring.y);
    let ghost=1.47*pigment(m,0.935)*fresnel*0.19;
    return vec4f(ao*gloss+ghost+pearl,1.);
}

fn dust(point:vec2f,m:Music)->vec3f {
    let flow=m.flow;
    let drums=m.drums;
    var sparkle=vec3f(0.);
    for(var i=0;i<3;i++) {
        let layer=f32(i);
        let p=rotate(point,0.04*flow+layer*0.82)*(6.+layer*6.7)+layer*15.+vec2f(0.31,0.076)*flow;
        let sector=floor(p);
        let n=hash(sector);
        let seed=hash(sector+11.);
        let d=rotate(fract(p)-vec2f(0.12+0.76*seed,0.12+0.76*n),-0.04*flow-layer*0.82);
        let intensity=pow(max(0.,cos(flow*2.3+n*TAU*2.)),12.);
        let tip=exp(-84.*length(d));
        let crossBeam=exp(-155.*min(abs(d.x),abs(d.y))-10.*max(abs(d.x),abs(d.y)));
        let flake=exp(-13.*length(d));
        let dye=2.6*mix(pigment(m,0.65),pigment(m,0.98),step(0.47,n));
        sparkle+=dye*(tip+0.076*flake+0.64*crossBeam)*(0.045+intensity*5.*(drums.z+0.48))*seed;
        sparkle+=3.*tip*intensity*seed;
    }
    return sparkle;
}

fn fluid(point:vec2f,m:Music,amount:f32)->vec4f {
    let f=m.flow;
    let spin=stage.view.z+0.36*sin(f*0.39);
    let pair=stage.decks[0].mixer.x*stage.decks[1].mixer.x;
    let d=(3.57+0.59*cos(0.58*f)+0.12*pair-0.55*smoothstep(0.33,0.72,m.pose.z))/(0.31+0.69*amount);
    let eye=rotate(vec2f(0.,-d),spin);
    let ro=vec3f(eye.x,d*(0.19+0.31*sin(f*0.35)),eye.y);
    let front=normalize(vec3f(0.,-0.24,0.)-ro);
    let right=normalize(cross(vec3f(0.,1.,0.),front));
    let up=cross(front,right);
    let ray=normalize(front*0.79+right*point.x+up*point.y);
    let t=(-1.06-ro.y)/min(-0.0001,ray.y);
    let poolEdge=1.-smoothstep(d-0.9,d+0.15,t);
    var matter=vec4f(0.);
    if poolEdge<1. {matter=lacquer(ro,ray,m);}
    let sky=dust(point,m);
    let space=smoothstep(0.42,0.88,amount);
    var film=matter.rgb+sky*space*(1.-matter.a)*(1.-smoothstep(0.36,0.63,m.pose.z));
    var coverage=mix(matter.a,1.,space);
    if poolEdge>0. {
        let p=ro+ray*t;
        let ripples=sin(29.*length(p.xz)-m.flow*10.)+0.44*sin(p.z*59.+m.flow*6.);
        let micro=noise(p.xz*vec2f(9.,34.)+m.flow*2.)-0.5;
        let reflection=normalize(vec3f(ray.x+0.028*micro,-ray.y+0.056*ripples+micro*0.13,ray.z));
        let reflected=lacquer(vec3f(ro.x,-2.12-ro.y,ro.z),reflection,m);
        let wave=stripLight(reflection,m)*pow(abs(ripples)*0.6,5.);
        let crest=echoAt(0.19*length(p.xz));
        let water=reflected.rgb*0.63+wave*(0.33+3.46*crest.x);
        film=mix(film,water,poolEdge);
        coverage=mix(coverage,max(space,reflected.a*0.5),poolEdge);
    }
    let wax=pow(1.-exp(-3.2*film),vec3f(1.15));
    return vec4f(wax,coverage*smoothstep(0.,0.18,amount));
}
fn camera(flow:f32, grade:f32, width:f32)->vec3f {
    let thrust=smoothstep(0.35,0.93,sin(flow*0.63+grade*9.));
    let bank=0.47*sin(flow*0.37)*smoothstep(0.27,0.65,width);
    return vec3f(4.6-2.45*thrust, bank, 0.19+0.55*sin(flow*0.54)*width);
}

struct Photon {
    @builtin(position) position: vec4f,
    @location(0) energy: vec3f,
}

fn random(n: u32) -> f32 {
    var x = n*747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return f32((x >> 22u) ^ x) * 2.32830644e-10;
}

fn hue(x: f32) -> vec3f {
    let base = 0.5+0.5*cos(TAU*(x+vec3f(0.,-0.33,0.33)));
    return base*base*base;
}

fn fold(u:f32, v:f32, f:vec4f, tide:f32) -> vec3f {
    let n=f.x;
    let h=f.y;
    let t=TAU*u;
    let a=t*n;
    let phase=tide*0.38+f.w;
    let petal=0.5+0.5*cos(a+0.42*v);
    let extent=0.2+0.94*f.z;
    let direction=vec2f(cos(t),sin(t));
    let family=i32(n+2.*h)%7;
    var p:vec3f;
    switch family {
        case 0: {
            let filigree=sin(h*a+phase+v*2.)*0.07;
            let r=0.09+(petal*petal+filigree+0.075)*(1.26+0.32*v);
            let q=rotate(direction*r,(0.11+0.105*f.w)*sin(a)+0.16*v);
            p=vec3f(q,0.57*sin(a+phase)+0.35*v+0.19*cos(h*t));
        }
        case 1: {
            let m=t*h+v*0.28+phase;
            let knot=vec3f(1.34*sin(m),0.85*sin(a+v*0.22),cos(m+a));
            let z=rotate(vec2f(knot.z,sin(m-a)),phase);
            p=vec3f(knot.xy,z.x)/(1.12+0.34*z.y);
        }
        case 2: {
            let side=select(-1.,1.,u>0.5);
            let q=PI*abs(2.*u-1.);
            let strut=sin(q*n+0.24*v);
            let rib=cos(h*q+v*0.31);
            let r=pow(abs(sin(q)),0.68)*(1.1+0.46*strut+0.27*rib+0.28*v);
            p=vec3f(side*r,0.96*cos(q+strut*0.41)+0.38*v*r+0.2*rib,
                     0.80*rib+0.64*cos(2.*q+phase)+0.43*v);
        }
        case 3: {
            let sector=round(u*n)/n*TAU;
            let w=(t-sector)*n;
            let r=0.11+1.28*(1.-abs(w)/PI)+0.24*v;
            let blade=rotate(vec2f(r,r*0.29*sin(h*w+phase)+0.17*v),sector);
            p=vec3f(blade,(1.-r)*1.2+0.28*sin(2.*w+v));
        }
        case 4: {
            let q=2.*u-1.;
            let folds=4.+h;
            let branch=sin(PI*q*folds+v*0.34);
            let z=rotate(vec2f(0.9*branch,0.34*v+0.22*sin(a+v)),2.8*q+phase+0.26*v);
            p=vec3f(2.6*q+0.35*cos(a),z);
        }
        case 5: {
            let r=0.68+0.23*cos(a*2.+phase)+0.35*v;
            let q=rotate(vec2f(r*cos(t),0.68*cos(a+t*h)+0.47*v),0.75*sin(a)+phase);
            p=vec3f(1.46*q.x,r*sin(t)+0.33*cos(a),q.y);
        }
        default: {
            let z=cos(n*t+v);
            let branches=sin(3.*t+phase);
            let stem=vec2f(sin(2.*a+phase+v)*0.36+0.89,cos(a*h+phase+v)*0.33)*petal;
            p=vec3f(rotate(stem+vec2f(0.6+0.28*v,0.),t+0.26*z),0.72*branches+z*0.62);
        }
    }
    let q=rotate(p.xy,0.14*sin(p.z*2.+phase)+0.17*f.w+0.07*v);
    return vec3f(q*vec2f(1.31,1.),p.z)*(0.71+0.17*extent);
}

fn interpret(u:f32, v:f32, cue:Direction, tide:f32)->vec3f {
    let a = fold(u,v,cue.previous,tide);
    let b = fold(u,v,cue.next,tide);
    let t = cue.motion.x;
    let path = mix(a,b,t);
    let sweep = 4.*t*(1.-t);
    return path + sweep*(0.49*cross(a,b) + 0.18*path);
}

// Timbre drives the body. The notes of the chord describe separate paths
// around it, in the same camera as the valley.
fn tendril(vertex:u32,id:u32,w:f32,m:Music)->Photon {
    let note=id%12u;
    let chord=mix(stage.decks[0].pitch[note/4u],stage.decks[1].pitch[note/4u],w);
    let strength=smoothstep(0.071,0.33,chord[note%4u]);
    if strength<0.002 {return Photon(vec4f(0.,0.,0.,1.),vec3f(0.));}
    let u=f32(vertex)/512.;
    let seed=random(id);
    let delta=seed-0.5;
    let phase=f32((note*7u)%12u)*TAU/12.;
    let path=flight(m);
    let b=anatomy(m,path.eye);
    let anchor=b.axis-path.eye;
    let trace=stage.trace[vertex];
    let tap=echoAt(u*0.51);
    let roll=phase+b.tilt+0.37*sin(m.flow*0.48);
    let flare=0.53+0.71*strength+0.46*tap.x;
    let radius=(0.23+u*flare*2.25)*(1.+delta*0.16);
    let ripple=trace.w*0.071+(trace.y-trace.x)*0.04;
    let phase2=roll+u*u*(2.6+1.17*cos(phase))-0.42*sin(m.flow*0.84+5.*u+phase);
    let q=rotate(vec2f(radius,0.13*delta+u*(0.68*delta+ripple+delta*0.25*sin(21.*u+m.flow))),phase2);
    let p=anchor+vec3f(q,1.4*u*sin(phase*2.+m.flow+3.*u)+0.21*delta);
    let turned=rotate(p.xz,stage.view.z);
    let tilted=rotate(vec2f(p.y,turned.y),-path.tilt);
    let z=max(0.03,tilted.y);
    let xy=rotate(vec2f(turned.x,tilted.x),-path.bank)*vec2f(stage.view.y/stage.view.x,1.)*1.42;
    let twist=0.39+0.61*pow(abs(cos(18.*u+phase+m.flow*2.)),7.);
    let glow=(0.051+0.39*pow(seed,7.))*strength*twist*(1.-u)*(0.55+tap.z*2.+m.voices.y);
    let color=mix(pigment(m,0.52+0.04*cos(phase)),vec3f(1.,0.71,0.25),seed*seed);
    return Photon(vec4f(xy,z-0.03,z),glow*color*smoothstep(0.3,2.,z));
}

@vertex fn strand(@builtin(vertex_index) vertexIndex:u32, @builtin(instance_index) strandIndex:u32)->Photon {
    let u = f32(vertexIndex)/512.;
    let a = stage.decks[0];
    let b = stage.decks[1];
    let left = stage.direction[0];
    let right = stage.direction[1];
    let total = a.mixer.x + b.mixer.x;
    let w = b.mixer.x/max(0.00001,total);
    let m=music(w);
    if smoothstep(0.29,0.77,m.focus.x)>random(strandIndex+451u) {return tendril(vertexIndex,strandIndex,w,m);}
    if m.focus.y<0.001 && strandIndex<1152u {return Photon(vec4f(0.,0.,0.,1.),vec3f(0.));}
    let energy = mix(a.levels,b.levels,w);
    let shape = mix(a.shape,b.shape,w);
    let motion = mix(left.motion,right.motion,w);
    let filterAmount = mix(a.mixer.y,b.mixer.y,w);
    let stereo = mix(a.change.x,b.change.x,w);
    let travel = stage.view.w;
    let pulse = mix(exp(-fract(a.clock.y)*10.),exp(-fract(b.clock.y)*10.),w);
    let pitch = mix(a.pitch[1], b.pitch[1], w);
    let beatLight = 0.18*pulse + 0.67*energy.w + 0.4*motion.y;
    let mass = clamp(energy.x,0.,1.);
    let tide = 0.48*travel + pitch.z*0.28;
    let id = strandIndex;
    let seed = random(id+713u);
    let r = random(id+138u);
    let jitter = random(id*121u+vertexIndex);
    let wide = smoothstep(0.65,1.,seed);
    let comb = round((r-0.5)*12.)/6.;
    let v = (comb+(seed-0.5)*0.027+0.27*wide*(r-0.5))*(0.30+stereo*0.86+0.35*wide);
    let detune = (seed-0.5)*0.00042*(0.5+energy.z);
    var p = interpret(u+detune,v,left,tide);
    if w>0.0001 {
        p=mix(p,interpret(u+detune,v,right,tide),w);
    }
    let theta = u*TAU;
    let grade = motion.z;
    let tideform = mix(mix(left.previous,left.next,left.motion.x),mix(right.previous,right.next,right.motion.x),w);
    let plane = smoothstep(0.25,0.56,shape.z)*(1.-smoothstep(0.32,0.61,shape.y));
    let choir = (1.-smoothstep(0.11,0.25,grade))+smoothstep(0.47,0.62,grade)*(1.-smoothstep(0.72,0.83,grade));
    let relief = max(plane,choir);
    let cell = vec2f(2.*u-1.,2.*r-1.);
    let mode = vec2f(tideform.x,tideform.y)*PI*0.52;
    let phase = 0.53*tide;
    let wave = sin(mode.x*cell.x+phase)*sin(mode.y*cell.y)+cos(mode.y*cell.x)*sin(mode.x*cell.y-phase);
    let nodal = exp(-15.*abs(wave));
    let pleat = round(cell.y*12.)/12.;
    let s = abs(cell.x);
    let f = sin(phase+pleat*mode.x);
    let line = vec3f(3.6*cell.x,pleat*1.86+s*f,pleat*(2.*s-1.)*2.2+0.25*wave);
    let angle=TAU*pleat*(0.5+0.046*mode.y);
    let ray = vec3f(rotate(vec2f(cell.x*3.9,0.005*wave+0.034*v),angle),s*2.6*f);
    let spikes=smoothstep(-0.62,0.55,sin(tideform.x*1.35+phase+0.58*tideform.w));
    let object=mix(line,ray,spikes);
    let roll = rotate(vec2f(cell.y*1.94,0.54*wave+0.29*sin(cell.x*5.+phase)+0.29*cell.y),0.69);
    let field = vec3f(3.7*cell.x,roll.x,roll.y);
    p=mix(p,mix(object,field,plane),relief);
    let flex = sin(theta*5.+travel*1.9+v*6.)*energy.x;
    p = vec3f(rotate(p.xy,0.32*filterAmount+mix(0.11,0.023,relief)*flex),p.z);
    p.z += 0.14*flex;
    let z = rotate(p.yz,0.31*sin(0.36*travel)+0.5*filterAmount);
    p = vec3f(p.x,z);
    let drift = rotate(p.xz,0.56*sin(0.24*travel)+0.17*shape.z);
    p = vec3f(drift.x,p.y,drift.y);
    let wing = smoothstep(0.13,0.83,grade);
    let scatter = 0.00026+wide*(0.013+0.086*choir)*(0.42+0.68*energy.z);
    p += scatter*(vec3f(jitter,random(id*17u+vertexIndex),random(id+vertexIndex*97u))-0.5);
    let hush = 1.-smoothstep(0.17,0.51,energy.y+0.4*energy.z);
    p *= (0.58+0.24*mass+0.12*motion.y)*(1.-0.61*hush);

    // When a phrase returns, divide the original figure into a moving choir.
    let echo=mix(a.change.y,b.change.y,w);
    let pair=smoothstep(0.70,0.93,echo)*smoothstep(-0.46,0.48,sin(0.78*travel+3.*shape.w));
    let mirror=select(-1.,1.,id%2u==1u);
    let row=f32((id/2u)%3u);
    let span=(0.68+0.36*row)*(1.56+0.32*sin(0.78*travel+row));
    let hinge=rotate(vec2f(p.x,p.z),0.72*mirror*sin(0.63*travel+row));
    let echoPoint=vec3f(mirror*(span+hinge.x*0.69),p.y*0.73+0.59*cos(1.8*row+tide),hinge.y+row*1.82);
    if id<816u { p=mix(p,echoPoint,pair); }

    var weight = mix(0.0027+0.029*pow(seed,11.),mix(0.004+0.035*nodal,0.003+0.144*nodal+0.031*pow(abs(wave)*0.5,6.),plane),relief);
    weight*=1.+pair*0.84;
    var chroma = 0.55+0.45*sin(theta*2.+v*6.+tide);
    let waveNow=stage.trace[vertexIndex];
    let mono=(waveNow.x+waveNow.y)*0.5;
    let side=(waveNow.x-waveNow.y)*0.5;
    let low=waveNow.w;
    let phaseSpace=vec3f(mono+0.64*side,waveNow.z-0.63*side,low*1.6);
    let orbit=rotate(phaseSpace.xy,tide*0.71+v*1.62);
    let osc=vec3f(orbit,phaseSpace.z);
    let traceMix=0.74*smoothstep(0.13,0.86,m.voices.y+0.3*m.voices.z)*(1.-plane);
    let stroke=vec3f(0.29*side,0.41*mono-0.34*low,0.52*low);
    if id<816u {
        p+=mix(stroke*0.037,osc*(0.034+0.057*r),traceMix);
        weight*=1.-0.72*traceMix;
    }
    if id>=816u && id<1152u {
        let spoke=floor(f32(id-816u)/14.);
        let angle=TAU*spoke/24. + 0.12*tide;
        let stepPhase=floor(u*24.)/24.;
        let radial=0.1+stepPhase*stepPhase*(1.95+0.93*cos(4.*angle+tide));
        let twig=(u-stepPhase)*24.;
        let arc=0.13*stepPhase*sin(PI*twig);
        let branch=rotate(vec2f(radial+0.05*twig+0.03*v,arc+0.012*v),angle);
        let bone=vec3f(branch,stepPhase*1.65+sin(theta*2.+tide)*0.25);
        let extrusion=smoothstep(0.07,0.73,energy.z*0.6+motion.y*0.36+wing*0.24);
        let web=rotate(vec2f(3.8*(2.*u-1.),0.68*low+0.38*mono+0.075*v),angle);
        let drum=vec3f(web,side+0.81*cos(theta*2.+angle));
        p=mix(mix(p,bone,extrusion),0.5*drum+0.3*osc,traceMix);
        weight=mix(0.026*pow(1.-twig,4.)*extrusion,0.00056,traceMix);
    }
    if id>=1152u && id<1344u {
        let k = (f32(id-1152u)/192.-0.5)*2.;
        let z0 = (u-0.38)*12.;
        let depth = z0 + 2.6;
        let side = select(-1.,1.,k>0.);
        let x = 4.5*k + side*(0.41+0.56*sin(z0*0.88+tide*0.73));
        let a0 = vec3f(x,depth,1.0+shape.x*2.8);
        let mode = sin(a0.x*2. + tide)*sin(a0.y*1.7)*cos(a0.z)
                 - sin(a0.y*2. + tide)*sin(a0.x*1.7)*cos(a0.z*1.7);
        let wall = rotate(vec2f(x,-1.7+mode*(0.24+0.31*mass)),side*wing*1.04);
        let drape = vec3f(wall.x,wall.y*0.84,depth);
        let path = vec3f(1.8*p.x + side*(3.1+abs(k)*1.7),p.y*1.6+0.22*side,p.z+1.2+3.1*abs(k));
        p = mix(drape,path,smoothstep(0.29,0.75,shape.y));
        weight = 0.016*(0.19+0.65*abs(mode))*(1.+0.8*energy.w);
        chroma = 0.55+0.45*k;
    }
    if id>=1344u {
        let n = f32(id-1344u);
        let branch = floor(n/8.);
        let phase = TAU*branch/24. + 0.16*tide;
        let radius = (0.36+5.8*u*u)*(0.74+0.26*sin(2.*phase+travel));
        let spray = rotate(vec2f(radius,0.18*sin(u*9.+seed*2.+tide)*u),phase);
        let gust = vec3f(spray, 0.95-3.6*u + 0.31*r);
        p = mix(p*0.94,gust,smoothstep(0.06,0.71,beatLight));
        weight = 0.055*(1.-u)*(0.07+beatLight*1.35);
    }
    if m.focus.y<0.001 {
        let k=f32(id-1152u);
        let lane=floor(k/32.);
        let amount=random(id)-0.5;

        let angle=lane*TAU/12.+tide*0.42;
        let voltage=0.13*amount+0.18*low+0.068*mono;
        let path=rotate(vec2f(u*4.6+0.27,voltage+0.021*side),angle);
        p=vec3f(path,1.1-3.94*u+0.4*side);
        weight=(0.029+0.019*seed)*pow(1.-u,1.45)*(0.1+m.drums.z*1.3);
    }
    let yaw = stage.view.z;
    let xp = rotate(p.xz,yaw);
    let cam = camera(travel,grade,shape.z);
    let eye = vec3f(rotate(vec2f(xp.x,p.y+cam.z),cam.y),xp.y+cam.x);
    let distance = max(eye.z,0.03);
    let pos = eye.xy*vec2f(stage.view.y/stage.view.x,1.)*2.65;
    let hueBase = 0.42+0.57*grade+0.085*shape.w+0.38*m.signature.y;
    let iridescence = 0.018*(eye.z-4.5)+0.048*chroma+0.014*wide+0.1*filterAmount;
    let tint = hue(hueBase+iridescence);
    let rim = hue(hueBase+0.27+0.06*chroma);
    let dye = mix(tint,rim,smoothstep(0.75,0.77,r));
    let aura = (0.46+0.88*energy.y+0.66*beatLight)*exp(-max(0.,eye.z-4.)*0.41);
    if id>=816u {weight*=(1.-hush)*(1.-0.87*pair);}
    let wavefront=echoAt(0.093*length(p));
    let alpha = weight*(0.71+1.61*wavefront.y+1.12*wavefront.z)*aura*(0.70+0.64*chroma)*smoothstep(0.1,1.1,distance);
    let rays = smoothstep(0.62,0.9,seed);
    let sparkle = pow(max(0.,cos(theta*31.+seed*5.+tide)),52.);
    let grain = max(smoothstep(0.73,0.9,grade),choir);
    let power = (dye+0.005)*alpha*(0.80+1.55*rays*sparkle)*mix(1.,11.*pow(jitter,10.),grain);
    return Photon(vec4f(pos,distance-0.03,distance),power);
}

@fragment fn light(in: Photon) -> @location(0) vec4f {
    // Carry the luminous depth through the additive pass.
    return vec4f(in.energy,dot(in.energy,vec3f(1.))/max(0.001,in.position.w));
}

@group(1) @binding(0) var exposure: texture_2d<f32>;
@group(1) @binding(1) var lens: sampler;

fn sampleLight(uv:vec2f)->vec3f {
    return textureSampleLevel(exposure,lens,uv,0.).rgb;
}

fn graphite(point:vec2f,m:Music) -> vec3f {
    let size=stage.view.xy;
    let uv=point*vec2f(size.y/size.x,-1.)+0.5;
    let pixel=1./size;
    let offset=(uv-0.5)*pixel*1.5;
    let sharp=vec3f(sampleLight(uv-offset).r,sampleLight(uv).g,sampleLight(uv+offset).b);
    var halo=vec3f(0.);
    var dir=vec2f(0.72,0.69);
    for(var i=0;i<32;i++) {
        let r=(f32(i)+0.5)/32.;
        let beam=sampleLight(uv+dir*pixel*(0.8+31.*r*r));
        halo+=min(beam,vec3f(2.4))*(1.1-0.76*r);
        dir=vec2f(-0.73737*dir.x-0.67549*dir.y,0.67549*dir.x-0.73737*dir.y);
    }
    let color=m.pose.z;
    var stars=vec3f(0.);
    for(var j=1;j<=10;j++) {
        let h=f32(j);
        let uvx=vec2f(h*h*0.37,0.)*pixel;
        let uvy=vec2f(0.,h*h*0.62)*pixel;
        stars+=max(vec3f(0.),max(max(sampleLight(uv+uvx),sampleLight(uv-uvx)),max(sampleLight(uv+uvy),sampleLight(uv-uvy)))-1.5)*(1.-h*0.093);
    }
    let bloom=halo*0.027+stars*0.082;
    let film=(3.5*sharp+bloom*0.66)*size.y/540.;
    let peak=max(film.x,max(film.y,film.z));
    let bleach=max(1.-smoothstep(0.1,0.23,color),smoothstep(0.59,0.8,color));
    let ink=dot(film,vec3f(0.4,0.5,0.35));
    let reversal=(1.-smoothstep(0.045,0.135,color))*smoothstep(-0.5,0.56,cos(stage.view.w*1.07));
    let front=length(point)+0.087*sin(point.x*9.+stage.view.w)+0.14*noise(point*6.)-0.16*min(1.,ink);
    let negative=smoothstep(front-0.075,front+0.075,1.59*reversal-0.34);

    let positive=mix(1.-exp(-film-0.042*peak*peak),1.-exp(-vec3f(0.61,1.29,1.72)*ink*1.34),bleach);
    return mix(positive,vec3f(0.835,0.86,0.88)*exp(-vec3f(1.5,0.86,0.72)*ink*7.3),negative);
}


fn scene(point:vec2f,weights:vec2f)->vec3f {
    let m=music(weights.y);
    let f=m.focus;
    let exposureLevel=smoothstep(0.01,0.59,m.drums.w);
    let ink=smoothstep(0.14,0.69,f.y);
    let field=f.x+f.z;
    let solid=smoothstep(0.115,0.91,f.w/max(0.0001,f.w+field));
    let movement=smoothstep(0.04,0.93,f.z/max(0.0001,field));
    var color=vec3f(0.);
    if ink<0.999 {
        var glass=vec4f(0.);
        if solid>0.001 {glass=fluid(point,m,solid);}
        if glass.a<0.999 {
            if movement>0.001 {color=vault(point,m,movement);}
            else {color=valley(point,m);}
        }
        color=mix(color*(1.-0.54*solid),glass.rgb,glass.a);
    }
    if ink>0.001 {
        let stroke=graphite(point,m);
        color=mix(color,stroke,ink)+stroke*4.*ink*(1.-ink)*0.25;
    }
    if f.y<0.001 && f.x<=0.77 {
        let uv=point*vec2f(stage.view.y/stage.view.x,-1.)+0.5;
        let rays=sampleLight(uv);
        let reach=echoAt(0.43*length(point));
        let flare=clamp(m.arc.z*1.73+reach.y*1.68+m.voices.w*0.21,0.,1.);
        color+=1.-exp(-rays*flare*(0.31+4.3*f.z)*(1.-smoothstep(0.29,0.77,f.x)));
    }
    return color*exposureLevel;
}
