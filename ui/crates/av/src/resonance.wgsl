const PI = 3.141592654;
const TAU = 6.283185307;
@group(1) @binding(0) var radiance: texture_2d_array<f32>;
@group(1) @binding(1) var optics: sampler;

fn turn(v:vec2f, phase:f32) -> vec2f {
    let r = vec2f(cos(phase),sin(phase));
    return vec2f(dot(v,vec2f(r.x,-r.y)),dot(v,r.yx));
}
fn seed(id:u32)->f32 {
    let a=id*747796405u+2891336453u;
    let b=((a>>((a>>28u)+4u))^a)*277803737u;
    return f32((b>>22u)^b)*2.32830644e-10;
}
fn dust(p:vec2f)->f32 {
    let q=fract(p.xyx*vec3f(.1031,.103,.0973));
    let v=q+dot(q,q.yzx+33.33);
    return fract((v.x+v.y)*v.z);
}
fn cloud(p:vec2f)->f32 {
    let i=floor(p);
    let w=fract(p);
    let u=w*w*(3.-2.*w);
    return mix(mix(dust(i),dust(i+vec2f(1.,0.)),u.x),mix(dust(i+vec2f(0.,1.)),dust(i+1.),u.x),u.y);
}
fn centre(p:vec3f,m:Music)->vec3f {
    let reprise=smoothstep(.63,.93,m.memory);
    let phase=.5-.5*cos(TAU*m.progress);
    let rise=smoothstep(.62,.96,m.score.z)*smoothstep(.29,.68,m.arc.x)*(1.-.74*wings(m));
    let yaw=stage.view.z+rise*phase*(.26+.54*reprise)*sin(m.flow*.17);
    let v=turn(p.xz,yaw);
    let pitch=rise*(.07+.41*reprise)*phase*sin(m.flow*.13);
    let up=turn(vec2f(p.y,v.y),pitch);
    return vec3f(v.x,up.x,up.y-.85*phase*phase*rise*reprise);
}

fn screen(p:vec3f)->vec4f {
    let d=4.35-p.z;
    return vec4f(p.xy*vec2f(stage.view.y/stage.view.x,1.)*2.27,d-.12,d);
}
struct Music {
    score:vec4f,
    power:vec4f,
    arc:vec4f,
    mark:vec4f,
    phrase:vec4f,
    memory:f32,
    flow:f32,
    turntable:f32,
    voice:vec4f,
    progress:f32,
    activity:vec4f,
    deck:u32,
}
fn music(deck:u32)->Music {
    let parts=stage.parts[deck];
    let p=stage.decks[deck];
    let sharp=parts.focus*parts.focus*parts.focus;
    var m=Music(sharp/max(.0001,dot(sharp,vec4f(1.))),stage.music[deck].power,
        parts.arc,parts.identity,p.shape,p.change.y,p.clock.w,p.mixer.y,
        stage.music[deck].character,p.clock.z,stage.activity[deck],deck);
    let sustain=lyric(m)*(1.-garden(m));
    m.score+=sustain*vec4f(m.score.y,-m.score.y,-m.score.z,m.score.z);
    return m;
}

fn pulse(seconds:f32)->vec4f {
    let q=clamp(seconds*50.,0.,62.99);
    return min(vec4f(1.),mix(stage.attacks[u32(q)],stage.attacks[u32(q)+1u],fract(q)));
}
fn band(deck:u32,bin:u32,age:f32)->f32 {
    let strip=clamp(age*25.,0.,30.999);
    let i=4u*u32(strip)+bin/4u;
    let t=mix(stage.spectrum[deck][i],stage.spectrum[deck][i+4u],fract(strip));
    return min(1.,t[bin%4u]);
}
fn tide(m:Music)->f32 {
    return smoothstep(.035,.44,m.power.x+.16*m.power.y);
}
fn lyric(m:Music)->f32 {
    let slow=1.-smoothstep(.203,.284,m.voice.x);
    let air=mix(.027,.041,smoothstep(.39,.51,m.voice.z));
    return slow*(1.-smoothstep(air,air+.015,m.voice.y));
}
fn garden(m:Music)->f32 {
    return lyric(m)*smoothstep(.404,.511,m.voice.z);
}
fn cut(m:Music)->f32 {
    return smoothstep(.295,.431,m.voice.x)*smoothstep(.24,.52,m.mark.w);
}
fn wings(m:Music)->f32 {
    let chords=smoothstep(.288,.43,m.voice.z)*(1.-smoothstep(.05,.071,m.voice.y));
    return smoothstep(.34,.74,chords*(1.-.68*lyric(m)))*(1.-vault(m))*(1.-groove(m));
}
fn fast(m:Music)->f32 {
    return smoothstep(.43,.58,m.mark.w)*(1.-smoothstep(.29,.394,m.voice.x));
}
fn silver(m:Music)->f32 {
    return (1.-smoothstep(.16,.38,m.mark.z))*smoothstep(.045,.064,m.voice.y);
}
fn groove(m:Music)->f32 {
    let lock=smoothstep(.338,.536,m.mark.z+.73*length(m.mark.xy)-.61*m.mark.w);
    return lock*(1.-smoothstep(.262,.302,m.voice.x))*(1.-lyric(m));
}
fn vault(m:Music)->f32 {
    return smoothstep(.38,.437,m.voice.z)*smoothstep(.042,.052,m.voice.y)*(1.-smoothstep(.237,.312,m.voice.x))*(1.-groove(m));
}
fn street(m:Music)->f32 {
    return smoothstep(.34,.71,m.mark.w)*(1.-smoothstep(.219,.318,m.voice.z));
}
fn fault(m:Music)->f32 {
    let fracture=smoothstep(.044,.054,m.voice.y)*(1.-smoothstep(.364,.408,m.voice.z));
    return fracture*(1.-max(max(cut(m),groove(m)),max(lyric(m),vault(m))));
}
fn duet(m:Music)->f32 {
    let occupied=max(max(lyric(m),groove(m)),max(wings(m),vault(m)));
    let dry=max(max(fast(m),cut(m)),silver(m));
    return (1.-smoothstep(.07,.39,occupied+dry))*(1.-smoothstep(.037,.061,m.voice.y));
}
fn exchange(m:Music)->f32 {
    return smoothstep(3.45,5.1,m.activity.w)*smoothstep(1.69,3.17,m.activity.z);
}
fn keyLight(deck:u32,key:u32)->f32 {
    let i=key%12u;
    return smoothstep(.055,.243,stage.decks[deck].pitch[i/4u][i%4u]);
}
fn metal(m:Music)->vec3f {
    let water=mix(vec3f(.014,.49,1.2),vec3f(.065,1.29,.66),smoothstep(-.25,.29,m.mark.x-.31*m.mark.y));
    let paint=mix(water,vec3f(.42,.045,1.38),fast(m));
    return mix(paint,vec3f(.75,1.09,1.28),min(1.,cut(m)+.74*silver(m)));
}
fn flame(m:Music)->vec3f {
    let red=mix(vec3f(1.38,.46,.07),vec3f(1.49,.009,.031),smoothstep(-.08,.16,m.mark.y));
    let staticColor=mix(vec3f(1.23,.063,.43),vec3f(1.39,.47,.034),smoothstep(-.05,.26,m.mark.x));
    return mix(mix(red,vec3f(.46,1.5,.043),silver(m)),staticColor,vault(m));
}
fn bridge(m:Music)->f32 {
    return smoothstep(.12,.41,m.power.y+.65*m.power.z);
}
struct Surface {
    @builtin(position) pixel:vec4f,
    @location(0) position:vec3f,
    @location(1) dye:vec3f,
    @location(2) uv:vec2f,
    @location(3) finish:vec3f,
    @location(4) material:vec3f,
}
struct Facet {
    p:vec3f,
    color:vec3f,
    light:vec3f,
}
fn blend(a:Facet,b:Facet,x:f32)->Facet{
    return Facet(mix(a.p,b.p,x),mix(a.color,b.color,x),mix(a.light,b.light,x));
}

fn echoOf(deck:u32)->f32 {
    let cue=stage.music[deck].refrain;
    let live=stage.decks[deck].clock.x;
    let attack=smoothstep(0.,.09,cue.x);
    let exit=smoothstep(.0,.22,cue.w-cue.x);
    return attack*exit*smoothstep(.282,.493,cue.y)*smoothstep(.1,1.,live-cue.z);
}
fn hymn(deck:u32,delay:f32)->f32 {
    var strength=0.;
    for(var i=0u;i<8u;i++){
        let n=stage.music[deck].melody[i];
        let age=max(0.,n.x-delay);
        let strike=smoothstep(.65,1.,n.y)*smoothstep(.0,.137,age)*exp(-2.68*max(0.,age-.16));
        strength=max(strength,strike);
    }
    return strength;
}

fn stem(b:u32,m:Music)->vec3f{
    let t=.15*m.flow;
    let k=f32(b);
    let layer=select(1.,.47,b<2u);
    let x=select(4.15*sin(k*5.),select(-.83,1.1,b==1u),b<2u);
    let depth=select(-2.41-3.*seed(b*23u),select(.85,-.43,b==1u),b<2u);
    return vec3f(x+.52*sin(t+.7*k)*layer,-.03+.57*cos(k*4.+.35)+.19*sin(t*.54+k),depth);
}
fn blossom(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let pos=stem(b,m);
    let k=f32(b);
    let rank=u32(round(q*15.));
    let mark=stage.music[deck].pattern[rank];
    let open=hymn(deck,.012*k+.1*u);
    let sap=band(deck,rank,.086*k+.34*u);
    let song=clamp(.22+open*.34+bridge(m)*.32+sap*.31,.08,1.);
    let impact=m.score.z;
    let bloom=impact*smoothstep(.2,.38,m.phrase.z);
    let tear=impact-bloom;
    let gold=band(deck,rank,1.07*q);
    let theta=q*PI*1.999*6.183+select(.0,PI,s>0.)+.079*m.flow+.73*k+.27*m.score.w*sin(k+u*2.);
    let r=(.48+q*.59)*(.57+.59*song)+.1*mark.z;
    let grain=.05*sin(q*144.);
    let stemAngle=.76+grain+.53*(1.-song)-.69*u*q;
    let width=sin(PI*u)*(.064+.056*q)+.059*sin(PI*u*u);
    let offset=turn(vec2f(.038+u*r*cos(stemAngle),v*width),theta);
    let z=u*r*sin(stemAngle)+.24*sin(PI*u)+.096*abs(v)*sin(PI*u);
    let yz=turn(vec2f(offset.y,z),-.32-.62*sin(.147*m.flow+k)+.22*s);
    let xz=turn(vec2f(offset.x,yz.y),-.58*sin(1.71+k*.72+.18*m.flow));
    let size=select(.91,1.12,b<2u);
    let blade=vec3f(xz.x,yz.x,xz.y);
    let growth=pos+size*blade;
    let sheet=turn(blade.xy,.73*sap+1.1*gold+.28*(1.-cos(TAU*m.progress)));
    let whirl=turn(vec2f((.27+k*.21)*(.5+.83*gold),0.),2.4*k+.42*m.flow);
    let corona=vec3f(whirl+sheet*(1.23+.6*sap),1.22-.63*k+.66*blade.z);
    let chip=floor(4.*q);
    let stroke=band(deck,rank,.46*u);
    let torn=turn(blade.xy,.57*s*stroke+1.04*sap);
    let shift=(1.11*gold+.35*stroke)*(u+.7*q);
    let shard=growth+vec3f(torn*shift,1.12*shift-.38)+
        vec3f((chip-2.)*.31*stroke,.29*sin(q*25.)*(1.+sap),.32*gold);
    let p=mix(mix(growth,corona,bloom),shard,tear);
    let rose=mix(vec3f(1.04,.044,.08),vec3f(1.61,.41,.15),.59+.37*sin(theta));
    let blue=mix(vec3f(.008,.19,.51),vec3f(.044,.62,1.14),q*.96);
    let color=mix(rose,blue,clamp(smoothstep(-.11,.007,m.mark.y)+.04*sin(k),0.,1.));
    let lamina=pow(abs(v),3.);
    let core=mix(vec3f(.99,.58,.085),color,smoothstep(.01,.49,u));
    let pigment=mix(core,vec3f(.48,.85,1.32),.54*bloom*gold);
    let light=.034+.23*open+.42*lamina+.53*pow(1.-u,6.)+.57*sap*sap+1.19*bloom*gold;
    return Facet(p,pigment*(.25+.75*q)*(.86+.14*lamina),vec3f(.32,light,.55));
}
fn chimes(m:Music)->f32 {
    return wings(m)*(1.-smoothstep(.47,.68,m.phrase.y));
}
fn murmur(m:Music)->f32 {
    return m.score.z*(wings(m)-chimes(m));
}
fn boxKey(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet {
    let strike=stage.music[deck].melody[b];
    let tap=stage.music[deck].body[b];
    let shine=stage.music[deck].air[b];
    let k=f32(b);
    let ding=hammer(strike,.13*q);
    let crack=hammer(tap,.12*(1.-q));
    let top=hammer(shine,.089*q);
    let overtone=band(deck,2u*b+u32(s>0.),.37*q);
    let amount=clamp(.89*ding+.64*crack+.59*top+.57*overtone,.0,1.45);
    let fall=sin(.3*m.flow+k*.74);
    let x=.83*(k-3.5);
    let centre=vec3f(x,.38*fall+.18*sin(k*4.)-.58*crack+.24*ding,-.23+1.32*cos(k*.76+.139*m.flow));
    let angle=TAU*u;
    let width=sin(PI*q);
    let radius=.092+.22*width+.051*s+.10*amount;
    let d=radius+.013*v+.04*sin(3.*angle+.5*k);
    let p=turn(vec2f(d*cos(angle),d*sin(angle)),.51*q+.14*fall);
    let depth=turn(vec2f((q-.5)*1.71+.043*v,(.41+.26*s)*p.y),.27*fall-.51*amount);
    let tilt=turn(vec2f(p.x,depth.x),-.19+.33*fall+.34*ding);
    let color=mix(vec3f(.015,.068,.097),vec3f(.93,.33,.087),.43+.4*s);
    let edge=.61*smoothstep(.76,.98,abs(v))+.11;
    let lit=mix(color,vec3f(.14,1.,1.2),.49*top+.32*ding);
    return Facet(centre+vec3f(tilt,depth.y),lit*(.22+1.13*amount+.34*edge),vec3f(.77,edge+amount,.29+.6*amount));
}
fn formation(b:u32,m:Music)->vec4f {
    let t=m.flow;
    let alt=clamp(.58+1.62*m.mark.x-.63*m.mark.y,.17,1.2);
    let k=f32(b);
    let lead=vec4f(1.73*sin(t*.121-2.45+.59*alt),
             .15+.31*sin(t*.21+1.83*alt),.2+.45*cos(t*.093),.91+.14*cos(t*.113));
    let x=6.39*sin(.088*t+k*4.3);
    let flock=vec4f(x,1.29+1.81*sin(k*4.93+.124*t),-1.3-4.*seed(41u+b),.24+.38*seed(17u+b));
    let angle=k*2.39996+.28*t;
    let pulse=sin(m.progress*PI);
    let orbit=turn(vec2f(1.89+.59*sin(k*3.64)-.78*pulse-.29*m.arc.z,.0),angle);
    let free=vec4f(orbit*vec2f(1.41,.83),1.22*cos(1.81*k+.27*t)-.61,.63+.31*sin(k*1.96));
    return mix(select(flock,lead,b==0u),free,murmur(m));
}
fn feather(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet {
    let bird=formation(b,m);
    let t=m.flow;
    let k=f32(b);
    let tilt=.28+.38*sin(.141*t+2.12*k)+.2*m.turntable+murmur(m)*(1.26*sin(k*2.39996+.28*t)+.51);
    let bloom=hymn(deck,q*.14+u*.081+.033*k);
    let wing=.78*sin(t*1.57+.61*k-.71*q)+.17*m.arc.y+.79*bloom;
    let z=sin(wing+s*.65);
    let y=cos(wing+s*.65);
    let f=sin(PI*q*.83);
    let root=vec3f(.27*cos(q*1.94),q*y*s*1.02+.2*f,q*z*s);
    let d=vec3f(-.48-.43*f+.33*q-.21*bloom,.25*s*y+.44*s*q+.36*bloom,.32*s*z+.28*f);
    let section=pow(max(.0,sin(PI*u)),.67)*(.139-.061*q);
    let arc=s*sin(u*3.)*.16;
    let edge=v*section;
    let wave=pulse(.09+.46*q);
    var p=root+d*u+vec3f(edge*.3,arc+y*edge,z*edge+.1*abs(edge)+.18*arc+.73*abs(edge));
    p.y+=.19*u*u*q*sin(1.12*t-.68*q+k)+.18*m.arc.y*f;
    p.z+=.18*u*f;
    let xy=turn(p.xy,tilt);
    let xz=turn(vec2f(xy.x,p.z),-.15+.37*sin(k+.08*t));
    p=bird.xyz+vec3f(xz.x,xy.y,xz.y)*bird.w;
    let fire=select(vec3f(1.27,.106,.025),vec3f(.62,.91,1.08),s>0.);
    let vane=smoothstep(.19,.57,q)*(.09+.85*(1.-smoothstep(.36+.29*q,.64+.29*q,u)));
    let stripe=.5+.5*cos(29.*u-6.*q);
    let ink=mix(vec3f(.006,.011,.026),fire,(.16+.76*vane)*(.83+.17*stripe));
    let shimmer=wave.y*.18+wave.z*.6+bloom*(.87+2.*q)+murmur(m)*.69*wave.x;
    return Facet(p,mix(ink,vec3f(1.21,.88,.48),bloom*.56),vec3f(.24,.07+.42*shimmer,.42));
}

fn inkwell(n:vec4f,s:f32,q:f32,u:f32)->vec3f {
    let band=2.*n.z-1.;
    let p=2.*u-1.;
    let snap=(1.-exp(-14.*n.x));
    let angle=TAU*u;
    let time=.12+.81*snap+.51*n.x;
    let bend=angle*(2.+round(3.*n.z));
    let width=(.30+.56*n.y)*(1.-.24*min(1.,n.w));
    let sheet=sin(bend+2.55*q+time);
    let height=cos(2.*angle-s*1.6*q-.7*time);
    let wire=vec3f(1.26*sin(angle+.58*sheet+time)+.28*height,
        .75*height+.28*sin(2.*bend+time+s*q),.69*sheet+.7*q);
    let x=1.65*p;
    let slash=vec3f(x+.38*sin(bend+q*1.31),.46*sin(3.*angle+.65*q+time)+.57*q+.62*x*band,
        .64*cos(bend-time+q)+.24*height);
    let r=.62+.17*cos(bend+1.3*q+time)+.27*sin(2.*angle+time);
    let arc=vec3f(turn(vec2f(r+.54*q,.16*height),angle),.82*sheet);
    let stroke=mix(mix(slash,wire,smoothstep(.10,.34,n.z)),arc,smoothstep(.45,.78,n.z));
    let a=turn(stroke.xy,-.28+band*.49+.25*s*q);
    let shift=vec2f(1.26*band,.41*sin(3.6*n.z+1.78));
    return vec3f(shift+width*(.63+.44*snap)*a,stroke.z*width-.69*n.x);
}

fn script(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet {
    let note=stage.music[deck].melody[b];
    let t=note.x;
    let life=smoothstep(.0,.05,t+.006)*exp(-3.8*max(0.,t-note.w))*smoothstep(.3,.95,note.y);
    let sweep=min(1.,.16+t*6.4);
    let a=u*sweep;
    let h=s*sin(PI*u)*v;
    let p=inkwell(note,s,q-.5,a);
    let lift=vec3f(.008*h,h*.019,.022*v);
    let width=mix(1.,.12+.87*life,cut(m));
    let c=mix(vec3f(1.45,.011,.135),vec3f(1.,.29,.022),smoothstep(.15,.83,note.z));
    let ink=select(c,vec3f(.61,.89,1.),s<0.);
    let veins=pow(abs(2.*q-1.),7.);
    let color=mix(c*.016,ink,veins)*(.28+.74*sin(u*PI));
    return Facet(p*width+lift,life*color,vec3f(.63,.16*life,life));
}
fn cascade(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let j=16u*b+u32(round(q*15.));
    let t=m.flow;
    let f=f32(j)/128.;
    let a=TAU*f+.103*t+.16*s;
    let z=sin(3.*a);
    let topography=vec3f(1.25*(sin(a)+1.48*sin(2.*a)),.81*(cos(a)-1.31*cos(2.*a)),-1.19*z);
    let tangent=normalize(vec3f(1.25*(cos(a)+2.96*cos(2.*a)),.81*(-sin(a)+2.62*sin(2.*a)),-3.57*cos(3.*a)));
    let normal=normalize(cross(tangent,vec3f(0.,0.,1.)));
    let bin=(j*7u)/4u;
    let tone=keyLight(deck,bin);
    let knock=rhythm(deck,.057+.14*(1.+z));
    let hit=select(knock.y,knock.w,s>0.);
    let colorWave=.5+.5*cos(4.*a+.19*t+1.73*s);
    let width=.19+.28*colorWave+.46*tone+.25*hit;
    let angle=.91*cos(a-.24*t)+.46*s+.52*tone+.43*knock.x;
    let edge=(.05+u*width)*s;
    let depth=vec2f(cos(PI*v)*.124,.12*sin(PI*v))*(.71+.29*sin(PI*u));
    let xz=turn(vec2f(edge,depth.y),angle);
    let scale=.76-.15*m.arc.y+.11*m.arc.z;
    let tile=scale*topography+normal*xz.x+cross(tangent,normal)*xz.y+tangent*depth.x;
    let line=vec3f((f-.5)*10.,s*(.54+.12*z)+1.23*sin(a)+edge,-1.65+1.23*cos(2.*a));
    let score=line+vec3f(depth.x,.41*depth.y+.43*hit,depth.y+.66*tone);
    let curve=m.score.z+m.score.w+.48*m.score.y;
    let key=smoothstep(-.17,.22,m.mark.y);
    let curtain=smoothstep(.11,.31,m.mark.x);
    let reply=smoothstep(.61,.94,m.memory);
    let route=1.-abs(key-reply);
    let x=cos(a);
    let y=sin(a);
    let chordKnock=(.32+.52*key)*knock.z;
    let split=s*(1.15+.41*chordKnock-.31*m.arc.y);
    let lyre=vec3f(2.14*x+split,1.31*y+.26*sin(3.*a+s),1.16*sin(2.*a+.51*s));
    let crown=vec3f(x*(.58+1.91*curtain),y,.53*cos(a+s))*(edge*s+.21*hit);
    let rim=vec3f(-y*depth.x,x*depth.x,depth.y);
    let coil=lyre+crown+rim;
    let flat=vec3f((f-.5)*7.74+depth.x,s*(.26+.22*tone+abs(edge))+.57*cos(3.*a),depth.y+1.32*cos(a+s));
    let twist=turn(flat.yz,f*7.36+.14*t+.33*chordKnock);
    let course=mix(coil,vec3f(flat.x,twist),curtain);
    let p=mix(score,mix(tile,course,1.-route*(1.-curtain)),curve);
    let yz=turn(p.yz,.24*sin(t*.12)+.11*m.turntable);
    let xz1=turn(vec2f(p.x,yz.y),.41*cos(t*.09));
    let lemon=mix(vec3f(1.44,.73,.017),vec3f(.58,1.37,.28),key);
    let sky=mix(vec3f(.005,.91,1.28),vec3f(.063,.08,1.32),max(curtain,key));
    let raspberry=mix(vec3f(1.17,.006,.226),vec3f(.89,.29,1.41),key);
    let oyster=vec3f(.29,1.14,.93);
    let fabric=mix(raspberry,oyster,curtain);
    let note=mix(sky,fabric,.5+.5*s);
    let paint=mix(note,mix(lemon,vec3f(.84,1.,1.),curtain),smoothstep(.35,.94,colorWave));
    let stripe=smoothstep(.71,.78,u)-smoothstep(.82,.87,u);
    let face=paint*(.11+.78*tone+.17*knock.x+.19*hit+.13*stripe);
    let light=.08+.32*tone+.17*hit+stripe*.62*knock.z;
    return Facet(vec3f(xz1.x,yz.x,xz1.y-.41),face,vec3f(.58,light,.48+.4*tone));
}
fn arch(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let t=m.flow;
    let k=f32(b);
    let j=u32(round(15.*q));
    let key=keyLight(deck,7u*(j+b));
    let response=rhythm(deck,.051*k+.18*q);
    let force=.37*response.x+.23*response.z+.21*response.w;
    let leap=m.score.z*(1.-m.arc.y);
    let pitch=smoothstep(-.06,.26,m.mark.y);
    let swell=sin(.11*t+.47*k+.15*s);
    let theta=q*PI*.49;
    let z=.41-1.26*k+.29*swell;
    let aperture=1.23+.39*swell+.46*k-.68*m.arc.y+.54*leap;
    let base=vec3f(cos(theta)*aperture*s,-1.12+sin(theta)*aperture*1.37,z);
    let angle=.26+.71*theta+.26*sin(.63*k)+.85*leap;
    let tip=1.+1.47*seed(j+91u*b)+2.24*key+force;
    let length=.61+.71*sin(PI*u)-.58*pow(u,6.);
    let rib=vec2f(u*tip,cos(PI*v)*(.13+.044*k)*length);
    let fan=turn(rib,theta+angle-.51+.21*force);
    let spire=base+vec3f(s*fan.x,fan.y,.39*sin(PI*v)*length+.59*key);
    let arc=turn(spire.xy,.11*swell+.13*m.turntable);
    let face=select(-1.,1.,b%2u==0u);
    let w=(1.18+key*.53+.97*response.x+.39*response.w)*u;
    let r=.22*rib.y+.39*sin(5.*q+t*.38);
    let fang=vec2f(s*(2.77+.23*face+.12*k+.65*q-w+r),4.21*(.5-q)+.29*face+rib.y);
    let jaw=turn(fang,s*face*(.53+.44*q+.38*response.x)+.24*swell+.29*pitch);
    let spin=mix(arc,jaw,leap);
    let ice=mix(vec3f(.047,.562,.73),vec3f(.25,.118,1.31),pitch);
    let fire=flame(m);
    let blade=mix(ice,fire,.5+.5*cos(.61*k+q*5.81+.2*t));
    let seam=pow(max(.0,1.-abs(u-.13)),93.);
    let root=(1.-smoothstep(.0,.52,u));
    let shaft=pow(abs(sin(PI*v)),7.);
    let pigment=blade*(.031+.37*root+.42*seam+.16*shaft+leap*force*u)*(.44+key+.41*force);
    let light=.23*seam+root*(.14+.81*key+.55*response.w)+leap*force;
    return Facet(vec3f(spin,spire.z),pigment,vec3f(.81,light,.36+.73*force));
}
fn split(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music)->Facet{
    let k=f32(b);
    let t=m.flow*.11;
    let song=lyric(m);
    let echo=pulse(.071*k+.36*q);
    let breath=smoothstep(.034,.213,m.power.y+1.44*m.power.z);
    let end=1.-u;
    let phi=t+k*.46+.56*s;
    let width=.19+1.35*m.arc.x+.13*breath;
    let y=5.7*u-.68;
    let fall=.59*cos(2.4*u+phi)+.25*sin(7.*u+phi);
    let arc=width*(.22+1.17*pow(abs(end),1.4))+.32*fall;
    let hem=.11+.19*q;
    let x=.12+.19*k+2.28*q+hem*v+arc+.31*sin(4.*q+3.*u-phi);
    let z=1.11-.97*k+1.05*sin(q*5.33+u*1.73+phi)+.082*(1.-v*v);
    let lifted=ocean(m);
    let fold=vec3f(s*(x+lifted*lifted*2.47),
        y+.34*sin(q*PI+2.*u+phi)-.16*v+1.59*lifted,z-.56*lifted);
    let opening=.49+abs(2.*u-1.)*.64+.59*sin(q*PI)-m.arc.y*.28;
    let plane=turn(vec2f(.31+.17*k+.15*v+opening+q*2.7+1.67*duet(m),(u-.5)*8.),s*(.32+.27*sin(phi))+.42*fall);
    let tower=vec3f(s*plane.x,plane.y,.65-k*.8+v*.21+.58*cos(3.*u+7.*q+phi));
    let lamp=mix(flame(m),vec3f(1.34,.33,.023),song);
    let back=mix(vec3f(.013,.004,.009),vec3f(.007,.012,.048),song);
    let lit=.016+.29*pow(1.-q,8.)*(.15+breath)*(.4+.6*abs(cos(phi+8.*u)));
    let trim=.16*pow(abs(v),19.);
    let ink=back+lamp*(lit+trim*.23)*(.27+.74*u);
    return Facet(mix(tower,fold,song),ink,vec3f(.64,.19+.19*echo.z,.049+.06*echo.y));
}

fn hammer(n:vec4f,delay:f32)->f32 {
    let dt=max(0.,n.x-delay);
    return n.y*smoothstep(.0,.045,dt)*exp2(-9.*dt);
}
fn rhythm(deck:u32,delay:f32)->vec4f{
    var hit=vec4f(0.);
    for(var i=0u;i<8u;i++){
        let h=vec4f(hammer(stage.music[deck].bass[i],delay),hammer(stage.music[deck].body[i],delay),
            hammer(stage.music[deck].melody[i],delay),hammer(stage.music[deck].air[i],delay));
        hit=max(hit,h);
    }
    return hit;
}
fn foundry(m:Music)->f32{
    let exposed=smoothstep(.31,.45,m.phrase.z);
    let jaw=smoothstep(.78,.86,m.phrase.x)*(1.-exposed);
    let machine=silver(m)*max(exposed,jaw);
    let heat=(1.-smoothstep(.38,.53,m.phrase.y))*(1.-max(wings(m),max(cut(m),fast(m))));
    return max(machine,heat);
}

fn keyway(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let k=f32(b);
    let step=u32(round(q*15.));
    let stamp=stage.music[deck].pattern[step];
    let vowel=stage.music[deck].pattern[(step+8u)%16u];
    let t=m.flow;
    let tilt=smoothstep(.248,.5,m.phrase.z);
    let city=street(m);
    let floor=8.*fract((k-mix(.71,.51,city)*t)/8.);
    let depth=2.66-1.64*floor;
    let presence=smoothstep(.21,1.43,floor)*(1.-smoothstep(6.54,8.,floor));
    let density=dot(stamp,vec4f(.49,.16,.34,.19));
    let hit=rhythm(deck,.065*floor+.33*abs(.5-q));
    let level=band(deck,step,.098*floor+.071*u);
    let press=clamp(hit.x*.46+hit.y*.32+hit.z*.26+.19*dot(vowel,hit),0.,1.28);
    let d=seed(13u+step+89u*b+u32(s>0.)*49u);
    if city>.001 {
        let h=abs(2.*u-1.);
        let roll=PI*(v+.25);
        let sill=.89-.23*smoothstep(.74,.79,h)-.29*smoothstep(.944,.967,h);
        let base=vec2f(cos(roll),1.57*sin(roll))*(.31+.38*d)*sill;
        let distance=1.64+q*11.52+.36*sin(k*8.9)-.17*hit.x;
        let height=(.61+4.01*d*d+1.32*density+.46*level+.24*hit.z)*(.18+.82*presence);
        let shift=.51*sin(.24*t+.075*depth);
        let x=s*distance+base.x+shift;
        let noise=sin(261.*u+1.78*t)+sin(152.*u+8.*q-.63*t);
        let murk=select(.0,.23*h*noise,u<.5);
        let p=vec3f(x+murk,(2.*u-1.)*height-.97,depth+base.y+.11*cos(4.5*q));
        let bridge=smoothstep(.6,.87,m.memory)*m.score.z;
        let radial=turn(vec2f(3.76+.93*q+base.x-u*height*.76,base.y),PI*(q+.5*s)+.12*t);
        let arch=vec3f(radial,depth+.36*s*level);
        let lift=turn(p.xy,.17*s*m.score.z*(.47+level)+.11*s*m.arc.y);
        let block=mix(vec3f(lift,p.z),arch,bridge);
        let night=vec3f(.002,.008,.034);
        let neon=mix(vec3f(.019,.45,1.62),vec3f(1.74,.026,.19),smoothstep(.39,.6,d));
        let flare=smoothstep(.85,.98,h)+.17*level+.12*hit.z;
        let paint=mix(night,neon,clamp(.064+flare*.29,.0,1.))*presence;
        let light=(.16*press+.53*level+.4*hit.y+.55*hit.w)*presence;
        return Facet(block,paint,vec3f(5.,light,d));
    }
    let plane=2.*q-1.;
    let bank=.69*sin(9.*q+.38*t+.49*s);
    let gate=smoothstep(.85,1.,m.arc.x);
    let size=.25+.23*(d-.5);
    let cap=mix(.98,.74,gate*press);
    let bevel=smoothstep(.0,.091,u)*(1.-smoothstep(cap,1.,u));
    let angle=PI*(v+.25);
    let rim=1.+.025*sin(u*69.)+.068*pow(abs(sin(u*17.)),9.);
    let height=6.2-(2.21+.59*d+.64*density+press*1.18+1.31*level-.36*bank)*presence;
    let coords=turn(vec2f(size*cos(angle),.79*sin(angle)),s*(.29+.47*hit.w)*q+.2*bank);
    let dir=coords*bevel*rim*1.39;
    let axis=1.51*tilt+.11*sin(.91*k)+.12*sin(t*.082)+.14*hit.z;
    let fin=6.31*plane;
    let x=fin+dir.x+(.65+.38*s)*sin(2.*q+1.7*u+k)+.27*press*plane;
    let y=s*(mix(6.2,height,u)+.16*q);
    let z=depth+dir.y+u*(.3+.48*bank);
    let wall=vec3f(turn(vec2f(x,y),axis),z);
    let arc=turn(vec2f(dir.x+.16*bank,s*y),PI*q+.059*t+.12*u);
    let ring=vec3f(arc,z);
    let open=mix(wall,ring,smoothstep(.7,.96,m.memory));
    let hot=flame(m);
    let cool=metal(m);
    let tone=mix(hot,cool,smoothstep(.37,.68,q+.12*s+.13*hit.z));
    let ember=(.22+.78*smoothstep(.62,.99,u))*(.117+.24*press);
    let ink=mix(vec3f(.012,.011,.031),tone,ember);
    let strike=press*.51+hit.w*.4+hit.y*.51*d;
    return Facet(open,ink*presence,vec3f(5.,strike,d));
}

fn relief(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet {
    let t=m.flow;
    let k=f32(b);
    let grain=seed(b*16u+u32(round(15.*q)));
    let layer=(k+.93*q)/8.;
    let z=1.46-8.42*layer;
    let bin=select(b,b+8u,s>0.);
    let race=fast(m);
    let angle=.41*sin(.16*t)+.11*stage.decks[deck].mixer.y;
    let r=1.-u;
    let delay=mix(r,abs(u-.5)*1.8,race);
    let age=.91*delay+.31*layer;
    let strike=band(deck,bin,age);
    let past=band(deck,bin,age+.096);
    let rim=band(deck,bin,.017+.31*layer);
    let hit=pulse(age);
    let peak=smoothstep(.09,.62,strike);
    let edge=abs(strike-past);
    let notes=keyLight(deck,7u*b+u32(s>0.));
    let grainWave=sin(7.3*u+5.*layer+angle)+.33*sin(14.1*u-2.*layer);
    let tooth=(1.26*peak+.26*grainWave+.45*hit.y+.43*edge+.15*notes);
    let taper=m.score.z+.56*m.score.w+.27*m.score.y;
    let extent=.91+.22*race;
    let pull=1.42+1.47*layer+.32*sin(6.7*layer+.22*t);
    let recoil=.36*band(deck,select(1u,9u,s>0.),.34*layer);
    let profile=pull-tooth*taper*extent+.13*q-.094*peak*grain-recoil;
    let zigzag=.04*grain*sin(83.*u+.31*t)+.04*cos(38.*u+.54*k);
    let x=(u-.5)*(7.2+11.*layer)+s*2.*(layer-.31);
    let fold=vec2f(x,s*(profile+.034*v+zigzag));
    let wave=turn(fold,.47*angle+.043*s+.015*grain);
    let eye=(.61+1.31*layer)*cos(PI*(u-.5));
    let spine=vec2f(s*(1.68+.91*layer+.17*q-tooth+.04*v+zigzag),x*.81);
    let gorge=turn(spine,angle-.17*eye*s+.41*sin(.37*k+t*.084));
    let phrase=smoothstep(.64,.89,m.memory);
    let reply=smoothstep(.205,.28,m.phrase.z);
    let split=mix(phrase,1.-reply,1.-race);
    let base=mix(wave,gorge,split);
    let bend=v*.13+.21*edge+.71*hit.x+.47*cos(5.*layer+u*4.1+.13*t);
    let p=vec3f(base,z+bend);
    let accent=mix(vec3f(.74,1.73,.012),vec3f(1.67,.032,.006),race);
    let steel=mix(vec3f(.016,.031,.084),vec3f(.012,.031,.29),race);
    let intensity=.043+.34*peak+.44*rim+.22*hit.z+1.42*edge;
    let thread=step(.93,grain);
    let ice=mix(vec3f(.67,1.,1.3),accent,smoothstep(.75,.84,grain+.39*hit.z));
    let hue=mix(steel,ice,smoothstep(.39,.66,rim+.36*grain));
    let amount=clamp((.31+.71*taper)*(intensity+.59*thread),.01,1.91);
    return Facet(p,hue*amount,vec3f(.67,amount,grain));
}
fn plate(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let k=f32(b);
    let t=m.flow;
    let teeth=2.*q-1.;
    let lane=u32(round(q*15.));
    let rise=select(-1.,1.,(b%2u)==0u);
    let step=stage.music[deck].pattern[u32(round(q*15.))];
    let stitch=dot(step,vec4f(.18,.29,.27,.25));
    let phase=8.*fract((k-.62*t)/8.);
    let distance=phase*.83+.66*q;
    let hit=rhythm(deck,.045*distance+.096*abs(teeth));
    let lift=hit.x*.74+.41*hit.y;
    let enter=smoothstep(.0,1.23,phase)*(1.-smoothstep(7.22,8.,phase));
    let timbre=band(deck,lane,.112*distance+.09*u);
    let press=clamp(.61-.61*m.arc.z+.61*m.arc.y-.71*lift+.72*timbre,.01,1.5);
    let z=2.68-distance*1.64;
    let taper=(.065+.096*stitch)*(.37+.74*sin(PI*u));
    let edge=v*taper;
    let part=1.27*press+.49*stitch+.31*hit.z+.44*timbre;
    let depth=z+.22*abs(v)+.44*sin(PI*u)+u*(.74-.6*press);
    let y=teeth*2.68+.29*rise-.68*u*teeth+edge;
    let x=3.64+abs(teeth)*.51-(1.14+part*.64)*u;
    let hinge=.18*sin(.23*t)+.81*teeth-.39*rise;
    let wing=turn(vec2f(x,y),hinge+.51*lift+.44*s*timbre);
    let wall=vec3f(wing.x*s,wing.y,depth);
    let angle=.99*teeth+k*.44+.134*t;
    let radius=3.83-(1.94+.71*press)*u+.19*stitch+.35*cos(k*.7+q*PI)+.41*hit.x;
    let rotor=turn(vec2f(radius,edge+.22*sin(PI*u+phase)),angle+.42*u+.74*lift);
    let iris=vec3f(s*rotor.x,s*rotor.y,depth+.31*cos(3.*q+k));
    let tooth=.16+abs(teeth)*2.48+.24*stitch;
    let reach=(.51+1.94*stitch+lift)*u;
    let bar=turn(vec2f(s*(tooth+.16*v),rise*(2.96-reach+.47*press+teeth*.37)),.52*rise+.39*sin(t*.21));
    let arch=vec3f(bar,depth-.23*abs(v)+.53*reach);
    let tempo=fast(m);
    let hard=cut(m);
    let entry=stage.music[deck].pattern[(u32(round(q*15.))+8u)%16u];
    let gleam=.24+.58*dot(entry,vec4f(.2,.39,.18,.31));
    let imprint=1.7*teeth+.17*v+.28*stitch;
    let branch=turn(vec2f(imprint*2.63,s*(2.42-.22*press+(1.-u)*1.41-gleam*u*2.12)),
        rise*(.06+.27*m.memory)+.44*lift*s);
    let sky=vec3f(branch,depth+.71*hit.x+.53*cos(q*PI)*u);
    let chorus=smoothstep(.65,.96,m.memory);
    let phase2=1.31*sin(PI*m.progress)*m.arc.x;
    let returned=echoOf(deck);
    let sweep=turn(vec2f(x*(.74+.31*returned),s*y),k*.785398+.66*hit.x+.47*phase2+.73*returned);
    let blossom=vec3f(sweep*s,depth-1.53*u+.66*abs(v));
    let unfolded=mix(iris,blossom,.92*max(tempo,hard));
    let pose=mix(mix(wall,arch,tempo),sky,hard);
    let detail=duet(m)*exchange(m);
    let angle2=s*(.82+.35*teeth+.37*sin(k+u*3.2+.19*t))+.45*rise;
    let ribbon=vec2f((u-.5)*5.+teeth*.36,1.41+.66*rise+edge+.42*sin(6.1*u+.42*k+.47*t));
    let coil=turn(ribbon,angle2+.7*hit.y*teeth+.37*timbre);
    let loom=vec3f(s*coil.x,coil.y,depth-1.46*q+.81*sin(PI*u));
    let fold=mix(mix(pose,unfolded,chorus),loom,detail);
    let parting=turn(fold.xy, .26*rise*hit.z+.041*s*m.turntable);
    let origin=vec3f(parting*1.7,z);
    let point=mix(origin,vec3f(parting,fold.z),enter);
    let chrome=select(metal(m),flame(m),rise>0.);
    let iron=mix(vec3f(.074,.005,.003),vec3f(1.35,.082,.012),.25+.39*stitch+.21*hit.x);
    let bolt=select(vec3f(1.41,.012,.055),vec3f(.77,.84,.96),s>0.);
    let ribbonColor=select(vec3f(1.67,.29,.013),vec3f(.48,.7,1.17),rise>0.);
    let dye=mix(mix(mix(iron,chrome,max(tempo,.53*silver(m))),bolt,hard),ribbonColor,detail);
    let shadow=.056+.16*pow(abs(q),4.)+.067*rise;
    let flash=.68*stitch*hit.y+.88*step.w*hit.w+.17*hit.x+.18*hit.z+.47*timbre*timbre;
    let ink=mix(vec3f(.004,.004,.009),dye,clamp(shadow+.058+.44*flash,0.,1.03))*(1.-.67*returned);
    let rail=pow(1.-abs(v),5.)*max(hit.z,hit.w);
    return Facet(point,ink*enter,vec3f(.63,.017+.66*flash+rail,.22+.66*flash));
}

fn petal(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music)->Facet{
    let k=f32(b);
    let t=m.flow;
    let angle=k*2.39996+s*.45+.17*cos(t*.13);
    let r=1.35+sin(k*4.+m.mark.x);
    let e=pulse(.2+q*.42);
    let size=sin(u*PI);
    let a=angle+s*(1.48*u+.63*q)+.82*sin(.18*t+k);
    let bulge=.86*size*(.62+.57*bridge(m));
    let extent=.94+q*.88+.33*tide(m);
    let radius=.5+u*extent+.71*bulge+.081*v*size;
    let p=vec3f(turn(vec2f(radius,.24*q),a),r-1.78+q*.78+u*.42+abs(v)*.048*size);
    let turn3=turn(p.yz,.4*sin(t*.16)+.23*m.turntable);
    let body=vec3f(p.x,turn3.x,turn3.y);
    let hue=mix(vec3f(.015,1.12,.82),vec3f(.32,.012,1.5),seed(71u+b));
    return Facet(body,hue*(.11+.62*u*q),vec3f(.74,.14+.33*e.z,.48));
}

fn mercury(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let z=(f32(b)+.059*(q*15.+.5+.5*v))*.125;
    let x=(u-.5)*9.;
    let t=m.flow;
    let current=stage.music[deck].bass[b];
    let pressure=clamp(current.y*exp(-2.8*max(0.,current.x-current.w)),0.,1.);
    let flex=smoothstep(.135,.33,m.power.y);
    let response=smoothstep(.57,1.52,m.activity.z);
    let choir=smoothstep(1.66,2.8,m.activity.z);
    let glaze=response*(.65+.31*smoothstep(.043,.098,m.power.w));
    let distance=abs(x*.61+z*1.5-1.7*s);
    let strike=pulse(.154*distance);
    let ridge=sin(2.7*x+.59*t+s*1.4+3.5*z);
    let longwave=sin(x*1.12-.42*t+4.17*z+s);
    let small=sin(x*7.2+s*8.5*z+t*1.1);
    let bin=u32(round(15.*u));
    let before=max(1u,bin)-1u;
    let age=.91*z;
    let contour=band(deck,bin,age);
    let signal=mix(band(deck,before,age),band(deck,min(15u,bin+1u),age),.5);
    let charge=.54*strike.x+.21*strike.z+.16*pressure+.79*contour;
    let fold=(.29+flex*.16)*longwave+.23*ridge+.058*small+.18*charge+.74*(contour-signal);
    let wave=clamp(1.-abs(fold),.03,1.);
    let steep=pow(wave,4.);
    let y=1.18+1.81*z-.13*s+.46*fold-.51*flex*steep-.16*charge-.68*contour;
    let twist=.19*ridge+.45*glaze*longwave;
    let crest=turn(vec2f(x,s*y),.16*longwave+.12*s*glaze);
    let pos=vec3f(crest,2.-z*5.6+.53*steep+.37*twist-.018*v*v);
    let crease=vec3f(turn(vec2f((q-.5)*1.94+x*.94,s*(.32+u*1.8)+.31*ridge),
        s*(.28+.84*glaze)+.22*sin(.23*t)),1.4-4.*z+twist+v*.06);
    let angle=(x*.77+.39*t+.84*z)*s;
    let roll=turn(vec2f(.71+1.31*z+.14*ridge+.39*steep-.74*contour,.085*fold),angle);
    let braid=vec3f(x,roll.x+.28*longwave,roll.y-.59+.13*v);
    let cool=vec3f(.045,.066,.105);
    let hue=mix(cool,metal(m),.11+.19*steep);
    let shell=mix(mix(pos,crease,.84*glaze),braid,choir);
    return Facet(shell,hue,vec3f(1.94,.041+.38*charge,.56));
}

fn ocean(m:Music)->f32 {
    return (1.-garden(m))*smoothstep(.63,.92,lyric(m))*smoothstep(.185,.56,m.phrase.y);
}
fn fluke(u:f32,t:f32)->f32{
    return sin(1.4*t-u*3.)*.77*pow(1.-u,3.)+.19*sin(PI*u);
}
fn leviathan(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet{
    let child=id>=320u;
    let row=id%320u;
    let tide=ocean(m);
    let distance=smoothstep(.46,.84,m.phrase.y);
    let t=.16*m.flow+select(0.,2.5,child);
    let stroke=sin(t*1.4);
    let blue=vec3f(.011,.07,.157);
    let pearl=vec3f(.53,.76,.84);
    var dye=blue;
    var gleam=.1;
    var star=0.;
    var p=vec3f(0.);
    if row<128u {
        let a=TAU*(f32(row)+h)/128.;
        let y=sin(a);
        let z=cos(a);
        let belly=smoothstep(.24,.32,-y);
        let back=smoothstep(.0,.8,u);
        let cap=sqrt(max(0.,1.-pow(max(0.,u-.73)/.27,2.)));
        let throat=sin(a*41.+.6*sin(PI*u))*belly*smoothstep(.27,.74,u);
        let chin=1.-smoothstep(.0,.068,abs(y+.29-.48*smoothstep(.78,1.,u)));
        let lip=chin*smoothstep(.73,.77,u);
        let height=(.069+.54*back+.008*throat-.036*lip)*cap;
        let thickness=(.095+.52*back-.021*lip)*cap;
        p=vec3f((u-.5)*4.78,fluke(u,t)+height*y,thickness*z);
        let vein=pulse(.71*(1.-u));
        let voice=band(deck,6u+u32(7.*u),.78*(1.-u));
        let wave=cos(57.*u+1.1*sin(7.*a)+3.*sin(7.*u+2.*t));
        let stripe=.12+.28*pow(abs(wave),4.);
        let key=smoothstep(.72,.99,.7*y+.38*z+.14*wave);
        dye=mix(blue,pearl,sign(y)*.04+key*.62+belly*(.61+.33*throat))*(1.-lip*.96);
        dye+=vec3f(.012,.13,.21)*stripe*(.41+vein.y);
        gleam=.63+1.17*voice+1.48*vein.z+.91*vein.y;
        star=smoothstep(-.36,.1,y)*(.26+2.6*voice+3.1*vein.y+2.3*vein.z);
    }else if row<200u {
        let s=select(-1.,1.,row<164u);
        let a=(f32((row-128u)%36u)+h)/36.*TAU;
        let y=sin(a);
        let r=pow(max(0.,sin(u*PI)),.54);
        let x=1.0-u*(.74+.75*u)+.31*cos(a)*r;
        let sweep=-.67-.39*sin(1.18*t+s*.33)+.36*u;
        let v=turn(vec2f(1.86*u,.12*r*y),sweep);
        p=vec3f(x,-.083+v.y,s*(.41+v.x));
        dye=mix(blue,pearl,.12+.46*smoothstep(.03,.13,-y)+.26*smoothstep(.41,.96,u));
        gleam=.81;
        star=.67;
    }else if row<272u {
        let s=select(-1.,1.,row<236u);
        let a=(f32((row-200u)%36u)+h)/36.*TAU;
        let width=sqrt(max(0.,1.-u*u));
        let x=-2.57+.39*cos(a)*width+.15*sin(u*PI)-.66*u*u*u;
        let roll=turn(vec2f(u*1.32,.067*sin(a)*width+.16*sin(u*PI)),s*(.73+.27*stroke));
        p=vec3f(x,fluke(0.,t)+roll.y,s*roll.x);
        dye=mix(blue,pearl,smoothstep(.72,.98,u)*.49);
        gleam=.86;
    }else if row<296u {
        let a=(f32(row-272u)+h)*TAU/24.;
        p=vec3f(-.68-.34*u+.35*cos(a)*(1.-u),fluke(.35,t)+.23+.29*u,.104*(1.-u)*sin(a));
        gleam=.66;
    }else{
        let s=select(1.,-1.,row<308u);
        let a=(f32((row-296u)%12u)+h)*TAU/12.;
        let phi=PI*u;
        p=vec3f(1.29,fluke(.77,t)-.089,s*.59)+
            vec3f(sin(phi)*cos(a),cos(phi),sin(phi)*sin(a))*.048;
        dye=vec3f(.003,.009,.012);
        gleam=1.64;
    }
    let roll=turn(p.yz,.29*sin(.54*t)+.3);
    let xy=turn(vec2f(p.x,roll.x),.1+.26*sin(.72*t+.1));
    let yaw=turn(vec2f(xy.x,roll.y),.56*sin(.43*t)+.14);
    let size=select(.69+.56*distance,.38,child);
    let place=select(vec3f(1.48*sin(.29*t),.71+.14*sin(.73*t),-.65-.52*cos(t*.41)),
                     vec3f(-1.65+1.07*sin(.4*t),-.036+.27*cos(.56*t),-1.07),child);
    let arrive=select(tide,smoothstep(.37,.83,tide),child);
    let travel=vec3f(-4.*(1.-arrive),.38*(1.-arrive),-6.5*(1.-arrive));
    let body=place+travel+size*vec3f(yaw.x,xy.y,yaw.y);
    return Facet(body,max(vec3f(.0),dye)*arrive,vec3f(4.,gleam*arrive,star));
}
fn carp(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet {
    let mirror=id>=320u;
    let row=id%320u;
    let side=select(1.,-1.,mirror);
    let t=m.flow+.63*side;
    let lead=band(deck,select(7u,11u,mirror),.24*(1.-u));
    let surge=band(deck,select(4u,8u,mirror),.17*u);
    let gold=vec3f(1.34,.47,.043);
    let pearl=vec3f(.61,.91,1.09);
    let scale=select(vec3f(1.49,.009,.028),pearl,mirror);
    let coal=vec3f(.006,.006,.014);
    let azur=select(vec3f(.16,.008,.036),vec3f(.011,.049,.15),mirror);
    var p=vec3f(0.);
    var dye=scale;
    var flare=.23;
    var grain=.43;
    if row<112u {
        let a=(f32(row)+h)*TAU/112.;
        let r=.046+.35*pow(max(0.,sin(PI*pow(u,1.46))),.71);
        let y=r*sin(a);
        let z=r*cos(a);
        let cheek=smoothstep(.74,.77,u)*smoothstep(.9,1.,abs(cos(a)));
        let slit=1.-smoothstep(.006,.019,abs(y+.026+.36*(u-.96)));
        let mouth=slit*smoothstep(.887,.95,u);
        p=vec3f(1.61*u-.78,y+.043*sin(u*PI)+.027*cheek,.68*z);
        let mark=.5+.5*sin(u*22.+3.2*sin(2.31*a)+.96*sin(a*8.));
        let blotch=smoothstep(.55,.59,mark)*smoothstep(.45,.64,u);
        let belly=smoothstep(.22,.71,-sin(a));
        let ink=mix(azur,scale,smoothstep(.0,.8,.53+.38*mark+.41*belly));
        dye=mix(ink,select(gold,vec3f(1.44,.017,.014),mirror),blotch);
        dye=mix(mix(dye,pearl,.37*belly),coal,.98*mouth);
        flare=.16+lead*.47;
        grain=.42+.31*blotch;
    }else if row<136u {
        let s=select(1.,-1.,row>=124u);
        let a=(f32((row-112u)%12u)+h)*TAU/12.;
        let phi=u*PI;
        p=vec3f(.512,.086,.21*s)+.075*vec3f(sin(phi)*cos(a),cos(phi),sin(phi)*sin(a));
        let radius=length(p.xy-vec2f(.512,.086));
        let iris=1.-smoothstep(.044,.048,radius);
        dye=mix(mix(gold,coal,iris),coal,smoothstep(.051,.056,radius));
        flare=.77;
        grain=.96;
    }else if row<216u {
        let q=(f32(row-136u)+h)/80.;
        let age=.48*u+.14*q;
        let wave=band(deck,u32(4.+11.*q),age);
        let fan=(q-.5)*(1.41+.93*wave+.41*lead);
        let curl=sin(7.*q-t*1.64+u*4.);
        let r=u*(1.19+.39*abs(q-.54)+.13*curl+.04*sin(67.*q));
        let yz=vec2f(sin(fan)*r,.114*sin(19.*q+2.1*t-3.5*u)*u);
        p=vec3f(-.72-r*cos(fan),yz.x+.24*curl*u,yz.y);
        let hem=smoothstep(.81,.98,u);
        dye=mix(mix(azur,scale,.39+.56*wave),gold,hem*.89);
        flare=.11+wave*.52;
        grain=.34+hem*.49;
    }else if row<280u {
        let s=select(1.,-1.,row>=248u);
        let q=(f32((row-216u)%32u)+h)/32.;
        let r=.21+.55*pow(max(0.,sin(PI*q)),.83);
        let frill=sin(t*2.17+11.*q-4.9*u);
        p=vec3f(.34-1.02*q-u*(.37+.54*q),s*(.31-.27*q+u*r*(.69+.64*surge+.11*frill)),
            u*(.127*frill+.068*sin(41.*q+.28*t)));
        dye=mix(azur,scale,.13+.67*u+.18*surge);
        flare=.22+.49*lead;
    }else if row<312u {
        let s=select(1.,-1.,row>=296u);
        let q=(f32((row-280u)%16u)+h)/16.;
        let angle=-.67+.44*sin(1.93*t+.39*s)+.3*lead;
        let r=u*(.49+.27*sin(PI*q));
        let fin=turn(vec2f(r,.29*(q-.52)*u),angle+.71*(q-.52));
        p=vec3f(.37-.52*u+fin.y,-.04+fin.y,s*(.17+fin.x));
        dye=mix(azur,scale,u);
        flare=.14+.42*surge;
        grain=.24;
    }else{
        let s=select(1.,-1.,row>=316u);
        let a=(f32((row-312u)%4u)+h)*PI*.5;
        let wiggle=u*u*sin(5.*u-.71*t);
        p=vec3f(.7-.64*u+.18*sin(5.4*u),-.61*u+.24*wiggle+.011*sin(a),
            s*(.068+.34*u+.17*wiggle+.011*cos(a)));
        dye=gold;
    }
    let sway=.22*(1.-p.x);
    p.z+=sway*sin(2.28*t+3.3*p.x);
    let bank=turn(p.yz,.22*sin(.61*t));
    let yaw=turn(vec2f(p.x,bank.y),.62*cos(.38*t+.74*side));
    let xy=turn(vec2f(yaw.x,bank.x),.31*sin(.64*t)+.14*side+.18*lead);
    let travel=.22*t+.31*side;
    let duetBeat=exchange(m)*m.score.z;
    let crossing=cos(travel);
    let anchor=vec3f(side*(-.93+.47*crossing),side*(.59+.28*sin(travel))+.042,
        .43+.48*side*cos(.17*t)+.37*m.arc.y);
    let roll=turn(vec2f(side*xy.x,xy.y),duetBeat*side*(.73+.21*sin(1.67*t)));
    let shape=vec3f(roll,yaw.y);
    let burst=m.score.z;
    let recall=max(smoothstep(.69,.9,m.memory)*burst,duetBeat);
    let presence=duet(m)*(1.-burst+recall);
    let size=select(.91,.82,mirror)*(.81+.32*m.arc.x+.19*recall);
    let position=anchor+shape*size+vec3f(.0,0.,-7.8*(1.-presence));
    dye=mix(dye,mix(coal,scale,grain),duetBeat);
    return Facet(position,dye*presence,vec3f(6.,flare*presence,grain*presence));
}

fn conductor(m:Music)->f32 {
    let direct=(1.-street(m))*(1.-fault(m))*(1.-duet(m))*(1.-lyric(m))*(1.-wings(m))*(1.-fast(m))*(1.-silver(m))*(1.-groove(m));
    let echo=echoOf(m.deck);
    return clamp(direct*m.score.y+cut(m)*(1.-street(m))*(.13+.87*echo)*m.score.z,0.,1.);
}
fn gesture(b:u32,deck:u32)->vec4f{
    var reach=0.;
    var press=0.;
    var pluck=0.;
    var air=0.;
    for(var i=0u;i<8u;i++){
        let n=stage.music[deck].melody[i];
        let key=smoothstep(.1,.48,1.-abs(4.*n.z-f32(b)));
        let attack=n.y*smoothstep(0.,.36,n.x)*exp(-.81*max(0.,n.x-.4-n.w));
        reach=max(reach,attack);
        pluck=max(pluck,key*hammer(n,0.));
        press=max(press,hammer(stage.music[deck].body[i],.022*f32(b)));
        air=max(air,hammer(stage.music[deck].air[i],.024*f32(b)));
    }
    return min(vec4f(1.),vec4f(reach,press,pluck,air));
}
fn finger(d:u32,u:f32,angle:f32,g:vec4f,t:f32)->vec4f{
    let k=f32(d);
    let bend=.37*g.y+.57*g.z;
    let spread=.27+.05*sin(1.44*t+k*1.6);
    let start=vec3f(.915+.056*sin(1.7*k),-.285+k*.19,.02);
    let len=array<f32,5>(.93,1.,.91,.745,.79)[d];
    var p=start;
    var flex=1.-.66*g.x+.26*sin(t+.7*k);
    var yaw=(k-1.72)*spread*.44;
    if d==0u {
        yaw=-.061+.12*bend;
        flex=.15+.24*bend;
    }
    if d==4u {
        p=vec3f(.39,-.274,.01);
        yaw=-.87;
        flex=.03;
    }
    var dir=vec3f(0.);
    var j=u;
    var span=.46;
    for(var joint=0u;joint<3u;joint++){
        let portion=clamp(j,0.,span);
        if j>=0. {
            var a=-flex*(.43+.84*f32(joint))-.14*bend;
            if d>0u{a-=.43*bend;}
            if d==4u {
                a=-.31+.22*f32(joint);
                yaw=-.85+f32(joint)*(.56+.19*bend);
            }
            dir=vec3f(cos(yaw)*cos(a),sin(yaw)*cos(a),sin(a));
            p+=dir*portion*len;
        }
        j-=span;
        span=select(.23,.31,joint==0u);
    }
    let knuckle=min(abs(u-.46),abs(u-.77));
    let tip=sqrt(max(0.,1.-pow(max(0.,(u-.912)/.088),2.)));
    let fillet=smoothstep(.006,.03,knuckle);
    let r=(.102-.021*u-.005*k+.012*max(0.,k-3.)*2.)*tip*(.78+.22*fillet);
    let x=normalize(cross(dir,vec3f(0.,1.,0.)));
    let y=cross(x,dir);
    p+=r*(x*cos(angle)*.89+y*sin(angle));
    return vec4f(p,knuckle);
}
fn playhand(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet{
    let hand=id/320u;
    let s=select(1.,-1.,hand==1u);
    let piece=id%320u;
    let d=min(4u,piece/40u);
    let t=.37*m.flow;
    let g=gesture(d,deck);
    var p=vec3f(0.);
    var edge=0.;
    var gild=0.;
    var shine=0.;
    let glove=piece>=200u;
    if !glove {
        let angle=(f32(piece%40u)+h)*TAU/40.;
        let joint=finger(d,u,angle,g,t);
        p=joint.xyz;
        edge=1.-smoothstep(.009,.022,joint.w);
        let nail=smoothstep(.78,.86,u)*(1.-smoothstep(.94,.99,u))*smoothstep(.7,.83,cos(angle));
        shine=(.014+.56*g.w+.21*g.z)*nail;
        gild=.61*edge+(.21+.36*g.w)*nail;
    }else{
        let theta=(f32(piece-200u)+h)*TAU/120.;
        let along=3.21*u-2.2;
        let taper=.22+.091*max(.0,-along);
        let palm=smoothstep(-.12,.44,along);
        let cap=1.-smoothstep(.894,1.025,along);
        let ridges=.014*cos(12.*theta)*palm;
        let width=mix(taper,.414,palm)*cap+ridges;
        let height=mix(.197,.15,palm)*cap+.026*sin(1.1*theta);
        let rib=.044*sin(PI*clamp(along,0.,1.));
        let fold=pow(max(0.,sin(along*56.)),7.);
        p=vec3f(along,width*sin(theta),height*cos(theta)+rib);
        p.z+=.025*fold*(1.-palm);
        gild=(1.-palm)*fold*.56+.8*(1.-smoothstep(.0,.037,abs(along)));
        shine=gild*(.12+.24*g.w);
        edge=.27+.73*cap;
    }
    let roll=.61+.53*sin(t*.29+2.*s);
    let tilt=turn(p.yz,roll);
    let orient=turn(vec2f(p.x,tilt.y),.26*sin(t*.43+s)+.16);
    let yaw=turn(vec2f(orient.x,tilt.x),.28+.13*sin(.53*t));
    let posture=vec3f(s*yaw.x,yaw.y*s,orient.y);
    let amount=conductor(m);
    let reach=amount*(.025+.975*smoothstep(.064,.89,g.x));
    let origin=vec3f(-(5.71-2.76*reach)*s,-.23*s+.18*sin(t*.54+s),.46+.18*s);
    let at=origin+posture*(1.29+.13*g.x);
    let accent=select(vec3f(.35,.75,1.5),vec3f(1.55,.038,.002),s>0.);
    let dye=mix(vec3f(.028,.029,.051),accent,gild);
    return Facet(at,dye,vec3f(3.,shine,.46+.49*edge));
}

fn body(b:u32,row:u32,u:f32,v:f32,m:Music)->Facet{
    let k=f32(b);
    let t=m.flow;
    let bird=formation(b,m);
    let tilt=.28+.38*sin(.141*t+2.12*k)+.2*m.turntable+murmur(m)*(1.26*sin(k*2.39996+.28*t)+.51);
    let a=(f32(row)+v)*TAU/16.;
    let edge=sin(u*PI);
    let r=pow(max(0.,edge),1.13)*.116*(.36+smoothstep(.38,.57,u));
    let span=1.-smoothstep(.75,.94,u);
    let eye=exp(-pow(abs(u-.81)*29.,2.));
    let radius=r*span+.069*eye;
    let tail=select(-1.,1.,row>7u)*.18*(1.-smoothstep(.0,.36,u));
    let fin=vec3f(-1.47+2.39*u,radius*sin(a)+tail+.084*edge+.18*smoothstep(.7,.84,u),radius*cos(a));
    let xy=turn(fin.xy,tilt);
    let xz=turn(vec2f(xy.x,fin.z),-.15+.37*sin(k+.08*t));
    let p=bird.xyz+bird.w*vec3f(xz.x,xy.y,xz.y);
    let gold=vec3f(1.1,.53,.13);
    let ink=mix(vec3f(.014,.018,.039),gold,smoothstep(.77,.87,u))+.6*eye*vec3f(.69,.025,.013);
    return Facet(p,ink,vec3f(.49,.1+.3*u,1.));
}

fn typebar(b:u32,j:u32,u:f32,h:f32,m:Music,deck:u32)->Facet{
    let note=stage.music[deck].body[b];
    let t=note.x;
    let force=smoothstep(.28,.91,note.y);
    let open=1.-exp(-26.*t);
    let after=exp(-7.8*max(0.,t-.066));
    let life=after*force;
    let s=select(-1.,1.,b%2u==0u);
    let n=f32(j/2u);
    let v=f32(j%2u)+h-1.;
    let polarity=select(-1.,1.,(j/2u)%2u==0u);
    let angle=n*PI*.25-v*.067+.51*open+note.z*PI*.25;
    let z=turn(vec2f(.46+.31*sin(2.*PI*u),.08*v),1.67*u+.67*open);
    let scale=(.46+.64*life)*(.72+.53*force);
    let dist=.16+.51*u+.065*v;
    let cutout=vec2f(dist,polarity*.19*sin(u*PI)*(.74-.24*open)+.069*v-.064*u*u);
    let plane=turn(cutout,angle);
    let arc=turn(vec2f(.51+.073*v,0.),angle+u*.73);
    let pose=mix(arc,plane,open);
    let roll=turn(vec2f(pose.x, .26*z.x+.43*polarity*sin(PI*u)+.11*abs(v)),s*(.31+open*.48));
    let ink=select(vec3f(.83,1.11,1.36),flame(m),polarity*s>0.);
    let xy=vec2f(s*(1.83+.39*open),-.13+.31*(note.z-.5)+.33*after);
    let p=vec3f(xy+scale*vec2f(roll.x,pose.y),.17+scale*roll.y-1.55*t);
    return Facet(p,ink*life*1.4,vec3f(.53,.16+.47*life,life));
}

fn sailScale(m:Music)->f32 {
    let close=(1.-smoothstep(.51,.85,m.phrase.x))*(1.-ocean(m));
    let near=.36+.44*smoothstep(.039,.119,m.phrase.y);
    return mix(.24+.18*m.arc.x+.17*ocean(m),near,close);
}
fn vessel(row:u32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let t=m.flow;
    let part=row/16u;
    let h=(f32(row%16u)+v)/16.;
    let theta=h*TAU;
    let phase=.31*t;
    let silk=vec3f(1.42,.47,.085);
    let wood=vec3f(.028,.006,.004);
    let brass=vec3f(.79,.26,.043);
    let mast=vec2f(-.078,1.06);
    let wind=band(deck,8u,.08+.18*u)+.57*band(deck,12u,.04+.11*h);
    var p=vec3f(0.);
    var c=wood;
    var glint=.24;
    if part==0u {
        let keel=pow(max(0.,sin(PI*u)),.78);
        let beam=.037+.084*(1.-keel);
        p=vec3f((u-.5)*1.44,beam-.11*keel*(1.+sin(theta)),.19*keel*cos(theta));
        c=mix(wood,brass,smoothstep(.96,.99,-sin(theta)));
    }else if part==1u {
        p=vec3f(mast.x+.012*cos(theta),u*mast.y,.012*sin(theta));
        c=mix(wood,brass,u*.71);
    }else if part<4u {
        let jib=part==3u;
        let edge=select(.594,-.456,jib);
        let x=mast.x+sign(edge)*.024+edge*(1.-u)*h;
        let y=select(.119,.147,jib)+select(.804,.684,jib)*u+.06*h*(1.-u);
        let belly=(1.-u)*sin(PI*h)*(.079+.24*wind+.034*sin(phase+4.1*u));
        let z=belly+.047*h*sin(phase+1.82*h+u)*(1.-u);
        p=vec3f(x,y,z);
        let seam=pow(abs(cos(21.99*u)),51.);
        let trim=smoothstep(.94,.99,h);
        let dye=select(silk,vec3f(1.09,.047,.009),jib);
        c=dye*(1.-.52*seam-.66*trim)*(.61+.34*h+.17*sin(u*4.4));
        glint=.19+.87*wind;
    }else if part==4u {
        let window=step(.42,fract(u*4.))*step(.57,sin(theta));
        p=vec3f(.076+u*.32,.077+.061*cos(theta),.098*sin(theta));
        c=mix(wood,silk,window);
        glint=window*1.06;
    }else if part==5u {
        p=vec3f(mast.x+.24*u,1.04-.087*(1.-u)*h+.018*sin(8.*u+1.42*t),
            .058*u*sin(6.*u+.86*t));
        c=vec3f(1.3,.017,.003);
    }else{
        let reach=select(.61,-.67,part==7u);
        p=vec3f(mix(mast.x,reach,u),mix(.97,.071,u)+.004*cos(theta),.004*sin(theta));
        c=brass;
    }
    let size=sailScale(m);
    let xy=turn(p.xy,.048*sin(t*.41)-.025);
    let roll=turn(vec2f(xy.x,p.z),.24*sin(t*.11));
    let water=-.628+.011*sin(.29*t);
    let floatAt=vec2f(.46*sin(.11*t-1.),water);
    return Facet(vec3f(floatAt+size*vec2f(roll.x,xy.y),1.29+roll.y*size),c,vec3f(.32,glint,.17));
}

fn kitePath(n:vec4f,b:u32,m:Music,age:f32)->vec3f {
    let k=f32(b);
    let origin=vec2f(.46*sin(.11*m.flow-1.),-.63)+sailScale(m)*vec2f(.01,.94);
    let side=select(-1.,1.,b%2u==0u);
    let d=n.z*TAU;
    let spark=vec3f(origin+vec2f((.6+.9*n.z)*age*side+.05*sin(15.*age+d),1.84*age-.74*age*age),1.3-.73*age);
    let rise=vec3f((n.z-.43)*3.29+1.57*side*age+.24*sin(k+6.*age),
        -.78+(1.-exp(-1.75*age))*(1.3+1.28*n.y)+.084*sin(10.*age),
        -.73+1.6*cos(.68*k)+age*1.44);
    let petal=stem(b,m)+vec3f(sin(d+k)*age*1.46,age*(1.14+.64*n.z),cos(d)*age);
    return mix(mix(spark,rise,wings(m)),petal,garden(m));
}
fn kite(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet {
    let b=id/80u;
    let note=stage.music[deck].melody[b];
    let k=f32(b);
    let age=note.x;
    let s=select(-1.,1.,id%80u<40u);
    let q=f32(id%40u/4u)/9.;
    let v=(f32(id%4u)+h)*.5-1.;
    let life=smoothstep(.0,.058,age+.008)*(1.-smoothstep(.59,1.6,age));
    let w=wings(m);
    let size=mix(.08,.34,w)*life*note.y;
    let angle=1.08*sin(age*10.+k+q*.61);
    let sway=turn(vec2f(.75*s*q+u*.49*s+v*.165,.27*sin(PI*u)),angle);
    let point=vec3f(.14*q-u*(.75-.26*q),sway.x,sway.y);
    let c=turn(point.xy,.34+2.*note.z-.24*age);
    let pos=kitePath(note,b,m,age)+size*vec3f(c,point.z);
    let ink=mix(vec3f(1.42,.27,.013),vec3f(1.37,1.27,.76),q);
    return Facet(pos,ink*life,vec3f(.27,1.24-1.08*smoothstep(.06,.47,age),.42));
}

@vertex fn skin(@builtin(vertex_index) a:u32,@builtin(instance_index) instance:u32)->Surface {
    let off=Surface(vec4f(0.,0.,1.,1.),vec3f(0.),vec3f(0.),vec2f(0.),vec3f(0.),vec3f(0.));
    let deck=instance/2048u;
    let id=instance%2048u;
    let m=music(deck);
    let u=f32(a/2u)/64.;
    let h=f32(a%2u);
    let q=f32((id/4u)%16u)/15.;
    let v=(f32(id%4u)+h)*.5-1.;
    let s=select(-1.,1.,id%128u>=64u);
    let f=m.score;
    var g=Facet(vec3f(0.),vec3f(0.),vec3f(0.));
    var uv=vec2f(u,v);
    var material=vec2f(0.);
    var print=0.;
    if id<1024u {
        let b=id/128u;
        if f.x>.0001 {
            let flight=wings(m);
            g=split(b,s,q,u,v,m);
            if flight>.005 {g=blend(g,feather(b,s,q,u,v,m,deck),flight);}
        }
        if f.y>.0001 {
            let f2=script(b,s,q,u,v,m,deck);
            if f2.light.z<.025 && f.y>.98 && groove(m)<.03 && fault(m)+garden(m)+street(m)<.03 {return off;}
            g=blend(g,f2,f.y/(f.x+f.y));
        }
        if f.z>.0001 {
            var setpiece=plate(b,s,q,u,v,m,deck);
            let room=foundry(m);
            material.x=f.z*room*(1.-wings(m));
            if room>.001 {setpiece=blend(setpiece,keyway(b,s,q,u,v,m,deck),room);}
            if wings(m)>.001 {
                let sequence=blend(feather(b,s,q,u,v,m,deck),boxKey(b,s,q,u,v,m,deck),chimes(m));
                setpiece=blend(setpiece,sequence,wings(m));
            }
            g=blend(g,setpiece,f.z/(f.x+f.y+f.z));
        }
        if f.w>.0001 {
            var shell=petal(b,s,q,u,v,m);
            let blade=silver(m);
            material.y=f.w*blade;
            if blade>.001 {shell=blend(shell,mercury(b,s,q,u,v,m,deck),blade);}
            let song=lyric(m);
            if song>.001 {
                let rib=split(b,s,q,u,v,m);
                let scroll=turn(rib.p.xy-vec2f(0.,1.4),.38*s*m.arc.x);
                let door=Facet(vec3f(scroll+vec2f(0.,1.4),rib.p.z),rib.color*1.22,rib.light);
                shell=blend(shell,door,song*(1.-garden(m)));
            }
            g=blend(g,shell,f.w);
        }
        let scale=groove(m);
        let glass=vault(m)*(1.-f.w);
        if scale>.001 {g=blend(g,cascade(b,s,q,u,v,m,deck),scale);}
        if glass>.001 {g=blend(g,arch(b,s,q,u,v,m,deck),glass);}
        material*=1.-max(scale,glass);
        material.x-=glass;
        let ridge=fault(m);
        if ridge>.001 {
            g=blend(g,relief(b,s,q,u,v,m,deck),ridge);
            material=vec2f(material.x*(1.-ridge),-ridge);
        }
        let city=street(m);
        if city>.001 {
            g=blend(g,keyway(b,s,q,u,v,m,deck),city);
            material=mix(material,vec2f(1.,.0),city);
            print=-city;
        }
        let plant=garden(m);
        if plant>.001 {
            let mass=plant*(1.-.46*f.w);
            g=blend(g,blossom(b,s,q,u,v,m,deck),mass);
            material*=1.-mass;
            print=mass*(f.y+.74*f.w+f.z*(1.-smoothstep(.12,.42,m.phrase.z)));
        }
    }else if id<1152u {
        let flight=f.x*wings(m)+murmur(m);
        if flight<.38 {return off;}
        let b=(id-1024u)/16u;
        g=body(b,id%16u,u,h,m);
        g.p=mix(formation(b,m).xyz,g.p,smoothstep(.38,.86,flight));
        g.color*=flight;
        uv=vec2f(u,0.);
    }else if id<1280u {
        let strength=(1.-groove(m))*(1.-street(m))*(f.y+.37*f.z*cut(m))*(1.-.78*conductor(m)*bridge(m));
        if strength<.025 {return off;}
        let j=id-1152u;
        let x=(f32(j%4u)+h)*.5-1.;
        g=typebar(j/16u,j%16u,u,h,m,deck);
        g.color*=strength;
        g.light.z*=strength;
        if g.light.z<.034 {return off;}
        uv=vec2f(u,x);
    }else if id<1408u {
        let show=lyric(m)*(f.x+f.w)*(1.-garden(m));
        if show<.29 {return off;}
        g=vessel(id-1280u,u,h,m,deck);
        g.color*=show;
    }else{
        let population=(f.x+f.w)*min(1.,wings(m)+lyric(m));
        if duet(m)*(1.-f.z+f.z*max(smoothstep(.69,.9,m.memory),exchange(m)))>.13 {
            let child=id-1408u;
            g=carp(child,u,h,m,deck);
            uv=vec2f(u,f32(child%320u)+h);
        }else if ocean(m)>.044 && f.x+f.w>.65 {
            let child=id-1408u;
            g=leviathan(child,u,h,m,deck);
            uv=vec2f(u,f32(child%320u)+h);
        }else if population>.5 {
            let child=id-1408u;
            let n=stage.music[deck].melody[child/80u];
            if n.x>=1.6 || n.y<.42 {return off;}
            g=kite(child,u,h,m,deck);
            uv=vec2f(u,0.);
        }else{
            if conductor(m)<.02 {return off;}
            g=playhand(id-1408u,u,h,m,deck);
            uv=vec2f(u,h*.31);
        }
    }
    let p=centre(g.p,m);
    return Surface(screen(p),p,g.color,uv,g.light,vec3f(material,print));
}

@fragment fn shade(f:Surface)->@location(0) vec4f {
    let p=f.position;
    let dx=dpdx(p);
    let dy=dpdy(p);
    let n=normalize(cross(dx,dy)+vec3f(0.,0.,1e-9));
    let eye=normalize(vec3f(0.,0.,4.35)-p);
    let r=reflect(-eye,n);
    let key=normalize(vec3f(1.3,1.,.4));
    let diffuse=.12+.66*abs(dot(n,key))+.16*abs(dot(n,vec3f(-.5,.6,.12)));
    let strip=pow(max(0.,1.-abs(r.x+.48*r.y-.35)),9.);
    let flash=pow(abs(dot(r,key)),17.);
    let rim=pow(1.-abs(dot(n,eye)),3.);
    let edge=smoothstep(.86,.99,abs(f.uv.y));
    let groove=.78+.22*abs(f.uv.y);
    let copper=vec3f(1.1,.47,.084);
    let pearl=vec3f(.43,.77,1.);
    let pigment=f.dye/(.04+max(f.dye.x,max(f.dye.y,f.dye.z)));
    let spec=mix(.24*mix(copper,pearl,.5+.5*r.y),pigment,.78)*(.85*strip+1.24*flash+.28*rim+.1*edge);
    let glass=min(f.finish.x,1.);
    let chrome=max(.0,f.material.y);
    let streak=pow(max(0.,.5+.5*cos(66.*f.uv.x+2.*f.uv.y)),16.);
    let grain=.36+.64*smoothstep(.38,.98,abs(f.uv.y));
    let angle=r.y+.21*r.x;
    let white=pow(1.-clamp(abs(angle-.55),.0,1.),18.);
    let black=pow(max(0.,.97-abs(angle+.22)),6.);
    let rimLight=vec3f(.38,.83,1.42)*pow(abs(r.z),11.);
    let neon=mix(vec3f(.52,1.83,.09),vec3f(.83,.16,2.41),smoothstep(-.71,.92,r.x));
    let reflection=vec3f(.44,.58,.74)*(.046+.19*black+1.74*white)+rimLight*.46+neon*pow(max(0.,1.-abs(angle+.18)),21.);
    let steel=reflection*(.61+.6*edge+f.finish.y)+rim*vec3f(.17,.2,.24);
    let crest=pow(.5+.5*cos(f.uv.x*82.+4.*f.uv.y),44.);
    let relief=1.+glass*.63*crest*edge;
    let ink=f.dye*((1.-.62*glass)*diffuse+f.finish.y)*groove*relief+
        (spec+.042*streak*grain)*glass*f.finish.z+.09*flash*flash*f.finish.z;
    let shade=.9+.1*dust(floor(f.pixel.xy));
    let lacquer=f.dye*(diffuse*.51+f.finish.y*3.82)+
        f.finish.z*(.88*vec3f(.36,.53,1.)*white+rimLight*.23+vec3f(1.,.043,.019)*black*.54+.073*rim+.19*edge*strip);
    var lit=mix(mix(ink,steel,chrome),lacquer,select(0.,1.,f.finish.x==3. && f.material.x==0.));
    if f.material.y<-.001 {
        let v=f.uv.y;
        let h=f.finish.z;
        let inkline=pow(max(0.,1.-abs(v+.37)),17.);
        let ridges=pow(max(.0,.5+.5*sin(v*7.+11.*h+f.uv.x*18.)),3.);
        let stipple=dust(floor(f.pixel.xy*.75));
        let cut=step(.82+.09*stipple,h+.14*f.finish.y+.28*inkline);
        let valley=.003+.44*inkline+.097*ridges+1.49*cut;
        let grain=.38+.59*stipple;
        let ink=f.dye*valley*grain*(.65+.28*diffuse+.3*white);
        let tip=smoothstep(.84,.96,abs(v));
        let edge=f.dye*(.066*rim+.037*white+.046*strip)*stipple+.77*tip*cut*f.dye;
        lit=mix(lit,ink+edge,-f.material.y);
    }else if f.material.x>.001 {
        let u=f.uv.x;
        let v=f.uv.y;
        let led=1.-smoothstep(.055,.088,abs(fract(u*24.)-.5));
        let run=1.-smoothstep(.02,.08,abs(fract(8.*v)-.5));
        let strip=1.-smoothstep(.047,.136,abs(fract(2.*v)-.5));
        let pin=dust(floor(vec2f(16.*v,u*48.)));
        let slots=step(.63,pin)*led*(1.-run);
        let seams=strip*step(.71,u);
        let crease=pow(max(0.,1.-abs(u-.931)),118.);
        let keyLight=(.17+white*.65+.042*black)*vec3f(.176,.241,.452);
        let paint=pow(abs(normalize(f.dye+vec3f(.0001))),vec3f(2.));
        let counter=vec3f(.94,.81,.68);
        let stencil=slots+seams*.42+crease*1.71;
        let trim=mix(paint,counter,.19)*stencil*(.11+.83*f.finish.y);
        let base=.26*f.dye*diffuse+keyLight*strip+trim+(rimLight*.16+.046*rim)*f.finish.z;
        let city=base+f.dye*(.026+.18*pow(u,5.))*(.18+f.finish.y*2.);
        lit=mix(lit,city,f.material.x);

    }else if f.material.x<-.001 {
        let u=f.uv.x;
        let v=abs(f.uv.y);
        let border=pow(abs(2.*v-1.),16.);
        let lines=pow(max(0.,.5+.5*sin(u*243.)),19.)*smoothstep(.08,.52,v);
        let trim=pow(max(.0,1.-abs(u-.131)),216.);
        let bevel=step(v,.36)*step(.21,v);
        let beveled=bevel*white+border*.09+lines*.17+.1*strip;
        let details=(.22+f.finish.y)*vec3f(.81,.89,1.)*(.24*beveled+.43*trim);
        let gloss=f.dye*(.19+.64*strip+.86*f.finish.y+black*.71)+(.32*rimLight+.25*white)*(.61+f.finish.y);
        lit=mix(lit,gloss+details,-f.material.x);
    }else if f.finish.x>5.5 {
        let y=f.uv.y;
        let x=f.uv.x;
        let ring=fract(x*24.+.25*cos(.913*y));
        let frost=pow(max(0.,1.-ring),6.);
        let spot=step(.72,dust(floor(f.uv*vec2f(24.,.4))));
        let barb=pow(.5+.5*sin(y*2.782+sin(9.*x)),4.);
        let scale=select(.024+barb*.18,.021+frost*.11*(1.+spot),y<112.);
        let pearl=vec3f(1.23,.6,.25);
        let black=step(112.,y)*(1.-step(136.,y));
        let foil=mix(f.dye,pearl,scale*(1.-black));
        let glint=white*.26+rim*.24+.49*flash+.17*strip;
        lit=foil*(.08+diffuse*.82+f.finish.y)*(.68+.48*barb)+f.finish.z*glint*pearl*(1.-black);
    }else if f.finish.x>3.5 && f.material.x==0. {
        let uv=vec2f(f.uv.x*107.,f.uv.y*.67);
        let id=floor(uv);
        let small=smoothstep(.82,.99,dust(id));
        let spot=exp(-length(fract(uv)-.5)*10.)*small;
        let glaze=vec3f(.17,.62,1.31)*(.66*rim+.31*white+.071*flash)*f.finish.y;
        let glint=vec3f(1.85,.92,.45)*f.finish.z*(spot*1.97+.013*flash);
        lit=f.dye*(.29+1.12*diffuse)+glaze+glint;
    }
    if f.material.z<-.001 {
        let x=f.uv.y*34.;
        let y=abs(f.uv.x-.5)*83.;
        let grid=abs(fract(vec2f(x,y))-.5);
        let floorLight=step(grid.x,.27)*step(grid.y,.27);
        let chamber=dust(floor(vec2f(x,y)));
        let pulse=smoothstep(.78,.93,chamber+.17*f.finish.y);
        let warm=step(.93,dust(vec2f(floor(x),f.finish.z)));
        let color=mix(normalize(f.dye+.00001),vec3f(1.,.51,.089),warm);
        let wall=mix(vec3f(.002,.005,.02),f.dye,.19+.17*rim+.21*strip);
        let lamps=pulse*floorLight*(.22+f.finish.y*1.62);
        let adverts=step(.886,dust(vec2f(floor(x*.36),2.9*f.finish.z)))*step(.66,fract(y*.093));
        let base=wall+color*(lamps+adverts*1.48*floorLight+.26*step(.95,y/41.5));
        let road=mix(.14,1.,smoothstep(.31,.53,f.uv.x));
        lit=mix(lit,base*road,-f.material.z);
    }else if f.material.z>.001 {
        let q=f.uv*vec2f(22.,4.1);
        let dotCell=fract(q)-.5;
        let rad=length(dotCell);
        let size=clamp(.16+.32*f.finish.y+.19*strip,.12,.68);
        let tint=mix(f.dye,vec3f(1.39,.87,.21),smoothstep(.37,.9,abs(n.y)));
        let print=1.-smoothstep(size-.047,size+.047,rad);
        let jet=tint*(.04+print*(.72+1.41*f.finish.y));
        lit=mix(lit,jet,f.material.z);
    }
    return vec4f(lit*shade*exp(-.32*max(.0,-p.z)),1.);
}

struct Trace {
    @builtin(position) position:vec4f,
    @location(0) voltage:vec3f,
}
fn glow(p:vec3f,ink:vec3f,m:Music)->Trace {
    let q=centre(p,m);
    let d=screen(q);
    return Trace(d,ink*exp(-max(-q.z,0.)*.32)*smoothstep(.18,.96,d.w));
}
fn blank()->Trace {
    return Trace(vec4f(0.,0.,0.,1.),vec3f(0.));
}
fn frond(id:u32,a:u32,m:Music)->Trace {
    let band=id/128u;
    let k=f32(band);
    let h=seed(id);
    let along=f32(id%128u)/127.;
    let r=abs(2.*fract(f32(a)/128.)-1.);
    let cord=seed(11u*id+a/128u);
    let t=m.flow;
    let stamp=pulse(along*.71);
    let open=.25+.48*bridge(m);
    let hard=tide(m);
    let angle=array<f32,6>(-1.05,2.27,-2.4,1.79,-.41,.47)[band]+.17*sin(k+t*.12);
    let length=along*(1.47-.3*m.arc.y+.11*m.power.z);
    let phase=.25*t+k*5.7;
    let bow=.38*sin(length*3.+phase);
    let z=.52*cos(k+length*2.+t*.16);
    let radius=pow(max(.0,sin(PI*along)),.68)*(.64+open+.25*stamp.x);
    let theta=6.56*along+.92*sin(phase+along*6.)+phase+f32(id%2u)*PI;
    let psi=(1.18-.48*hard)*r+.46*bow;
    let curl=radius*(sin(psi)-sin(.46*bow)+.15*r*r*pow(h,4.));
    let lift=radius*(1.-cos(psi)+.19*hard*r);
    let rib=turn(vec2f(curl,.046*sin(PI*r)*(cord-.5)+.084*r*r*sin(9.*along+t+5.*r)),theta);
    let root=turn(vec2f(bow+rib.x,length-2.06+lift),angle);
    var p=vec3f(root*vec2f(1.39,.83),z+rib.y+.4);
    if band>1u {p.z-=2.+1.6*seed(band);}
    let color=mix(mix(metal(m),vec3f(.63,1.,.82),r*r),flame(m),.15+.57*seed(band)+.24*hard);
    let bud=smoothstep(.945,1.,r);
    let ink=color*(.016+.028*cord+.055*stamp.y)*(.15+.76*r)+
        bud*(.02+1.28*stamp.z+.33*stamp.y)*vec3f(1.,.51,.18);
    return glow(p,ink*m.score.w,m);
}
fn thread(id:u32,a:u32,m:Music)->Trace {
    let slot=id/96u;
    let deck=m.deck;
    let echo=echoOf(deck);
    let original=stage.music[deck].original[slot];
    let copy=smoothstep(.04,.93,echo)*(1.-step(.64,seed(id+445u)));
    let note=select(stage.music[deck].melody[slot],original,copy>.5);
    let age=note.x;
    let e=smoothstep(0.,.06,age+.005)*exp(-3.1*max(0.,age-note.w))*smoothstep(.25,.86,note.y)*smoothstep(.01,.31,abs(.5-copy));
    if e<.003 {return blank();}
    let u=f32(a)/512.;
    let h=seed(id);
    let q=f32(id%96u)/96.-.5;
    let v=select(-1.,1.,id%4u>=2u);
    let pt=inkwell(note,v,q,u*min(1.,.24+age*6.4));
    let wave=stage.trace[a];
    let stereo=vec3f(wave.x-wave.y,.6*wave.z,.58*wave.w);
    let bit=a+id*522u;
    let fog=vec3f(seed(bit),seed(3u+bit),seed(5u+bit))-.5;
    let jitter=stereo*(.015+.094*h*h)+fog*(.004+.18*pow(h,4.));
    let spread=copy*(m.score.z+.48*m.score.y);
    let angle=.39*spread*v;
    let r=turn(pt.xy*(1.+spread*.48),angle);
    let p=vec3f(r,pt.z+spread*(.74+q))+jitter;
    let shimmer=pow(seed(bit*15u),6.);
    let intensity=(.003+.042*h*h)*(.6+5.8*shimmer);
    let color=mix(vec3f(1.42,.042,.15),vec3f(.62,.91,1.1),step(.49,h));
    let tint=mix(color,vec3f(1.22,.82,.31),spread);
    let ink=((1.46-.48*copy)*m.score.y+(.32+1.12*spread)*m.score.z)*tint*intensity*e;
    return glow(p,ink,m);
}

fn flourish(id:u32,a:u32,m:Music)->Trace {
    let deck=m.deck;
    let i=id-768u;
    let lane=select(select(0u,1u,i<640u),select(2u,3u,i<256u),i<512u);
    let b=select((i/16u)%8u,(i/32u)%8u,lane>=2u);
    var n=vec4f(0.);
    switch lane {
        case 0u:{n=stage.music[deck].bass[b];}
        case 1u:{n=stage.music[deck].body[b];}
        case 2u:{n=stage.music[deck].melody[b];}
        default:{n=stage.music[deck].air[b];}
    }
    let age=n.x;
    let rest=select(.09,.89,lane==2u);
    let sustain=select(.0,min(rest,n.w),lane!=3u);
    let strength=n.y*exp(-max(0.,age-sustain)*array<f32,4>(3.3,5.5,2.5,10.)[lane]);
    let score=strength*smoothstep(.24,.72,n.y);
    if score<.002 {return blank();}
    let u=f32(a)/512.;
    let h=seed(id+17u);
    let r=seed(1881u+id);
    let s=select(-1.,1.,b%2u==0u);
    let pulse=1.-exp(-age*11.);
    let k=f32(b);
    let ink=vec3f(.52,.92,1.25);
    let fire=flame(m);
    let foil=vec3f(1.06,.72,.32);
    var p=vec3f(0.);
    var color=vec3f(0.);
    if lane==3u {
        let y=.46+.52*n.z+.41*age;
        let x=(seed(b+75u)*2.-1.)*1.68;
        let group=vec3f(x,y,.67+.45*cos(1.14*k)+.33*r);
        let ray=f32((i/2u)%4u);
        let tilt=.42+.71*s*n.z+.21*pulse;
        let dash=sin(PI*u)*sin(2.*PI*u)*.054*(.2+r);
        let axis=turn(vec2f((u-.5)*(1.74-.86*pulse)*(.29+.72*r),dash+.017*(h-.5)),tilt+ray*.7853982);
        p=group+vec3f(axis+.35*s*age,age*1.45);
        let tip=pow(max(.0,sin(PI*u)),11.);
        color=mix(ink,foil,r)*(.11+.88*tip)*(.8+.74*h);
        let sweep=fault(m);
        if sweep>.0 {
            let flip=select(-1.,1.,n.z>.34);
            let point=vec2f(s*(2.86+1.91*age)-2.1*u,flip*(1.76-u*1.13)-.81*age)+vec2f(.04*h,.47*r);
            p=mix(p,vec3f(point,.73+.18*s),sweep);
            color*=1.+sweep*tip*3.;
        }
    }else if lane==2u{
        let offset=.012*(vec3f(h,r,seed(id*32u))-.5);
        let filament=kitePath(n,b,m,max(0.,age-.29*(1.-u)))+offset;
        let digit=vec3f((n.z-.42)*5.73+age*s, .14*sin(u*TAU*4.+n.z*TAU)+.53*s,
            -1.+2.*h+1.4*u+.72*r);
        let visible=m.score.x+m.score.w;
        p=mix(digit,filament,min(1.,lyric(m)+wings(m)));
        let tail=smoothstep(.0,.13,age)*u*u;
        color=mix(foil,ink,h)*(.024+.066*pow(h,4.))*(.016+visible)*tail;

    }else if lane==1u{
        let side=s*(1.83+.39*(1.-exp(-26.*age)));
        let shift=-.13+.31*(n.z-.5)+.33*exp(-7.8*max(0.,age-.066));
        let theta=TAU*u;
        let shake=.018*sin(theta*7.+h)+.036*(r-.5);
        let v=(.38+.66*pulse+shake*2.)*vec2f(sin(theta)*.84,cos(theta));
        let l=turn(v,.45*s+n.z);
        p=vec3f(side,shift,.2-age)+vec3f(l,.54*sin(theta));
        color=mix(foil,ink,h)*(.06+h*h*.31)*(.78*m.score.y+.28*m.score.z*cut(m));
    }else{
        let theta=TAU*u;
        let r0=(.73+age*6.+h*.24);
        let root=vec3f(.35*s,-1.47,.24);
        p=root+r0*vec3f(cos(theta),.042*sin(theta*7.+r),.94*sin(theta));
        color=(ink+fire)*(.04+.098*h)*(.051*(1.-lyric(m))+m.score.y+.74*m.score.z+.31*m.score.w*(1.-lyric(m)));
    }
    let line=select(1.,1.-.83*max(fault(m),garden(m)),lane<2u);
    return glow(p,color*score*line,m);
}
fn tendons(id:u32,a:u32,m:Music)->Trace{
    let j=id/6u;
    let g=j%5u;
    let hand=j/5u;
    let deck=m.deck;
    let strength=gesture(g,deck);
    let amount=conductor(m)*strength.x;
    if amount<.2 {return blank();}
    let u=f32(a)/512.;
    let h=seed(id);
    let head=playhand(320u*hand+40u*g,1.,0.,m,deck).p;
    var lead=vec4f(0.);
    for(var i=0u;i<8u;i++){
        let n=stage.music[deck].melody[i];
        if n.y>.36 && (n.x<lead.x || lead.y==0.){lead=n;}
    }
    let end=inkwell(lead,1.,.11,.12+f32(g)*.18);
    let d=sin(u*PI);
    let tension=.04*sin(PI*11.*u+TAU*lead.z+lead.x*8.)*strength.z;
    let drag=.33*(.21-strength.y)*d;
    let slack=vec3f((h-.5)*.015,drag+tension,-.47*d);
    let p=mix(head,end,u)+slack*d;
    let bolt=pow(max(0.,1.-abs(u-lead.x*3.)),19.);
    let filament=(.012+.28*bolt+.095*strength.z)*(1.-.72*u);
    let color=mix(vec3f(.47,.71,1.33),vec3f(1.38,.132,.044),f32(hand));
    return glow(p,color*amount*filament,m);
}
fn bars(id:u32,a:u32,m:Music)->Trace{
    let sheet=id/32u;
    let tick=sheet%8u;
    let row=f32(id%32u);
    let deck=m.deck;
    let treble=sheet<8u;
    let n=select(stage.music[deck].body[tick],stage.music[deck].air[tick],treble);
    let height=select(.51,.34,treble);
    let life=smoothstep(.0,.025,n.x+.008)*exp(-max(0.,n.x-.042)*select(7.,12.,treble));
    let brightness=life*smoothstep(height,.86,n.y);
    if brightness<.001 {return blank();}
    let u=f32(a)/512.;
    let v=(row-15.5)/16.;
    let s=select(-1.,1.,tick%2u==0u);
    let source=vec3f(s*(1.02+1.17*n.z),-1.37+.09*sin(PI*v),.2);
    let x=3.4*v*(.18+.91*smoothstep(.0,.25,n.x));
    let y=2.18+.74*n.z;
    let endPt=vec3f(x-.9*s,-1.1+y+.24*sin(v*7.24),2.1);
    let up=vec3f(s*(.84+1.14*n.z),2.13,-2.3);
    let tip=vec3f(x*.87+.83*s,-.66-.89*n.z,1.8);
    let align=select(tip,endPt,treble);
    let beam=mix(select(up,source,treble),align,u);
    let ray=vec3f(beam.xy,beam.z+.64);
    let k=seed(id);
    let spark=select(smoothstep(.56,.85,k),.093+.18*k,id%7u>1u);
    let light=mix(flame(m),metal(m),select(.1,.98,treble));
    let taper=1.-smoothstep(.3,1.,u);
    return glow(ray,(light+.095)*brightness*spark*taper*(.25+2.5*m.score.z),m);
}
fn pollen(id:u32,a:u32,m:Music)->Trace {
    let b=id/96u;
    let r=id%96u;
    let u=f32(a)/512.;
    let h=seed(id);
    let k=f32(b);
    let t=.15*m.flow;
    let p=stem(b,m);
    let side=select(-1.,1.,id%2u==0u);
    let gold=vec3f(1.44,.42,.027);
    let root=vec3f(p.x+.23*sin(4.5*u+k+1.15*t),-4.6+.8*sin(k*4.7),p.z-.66);
    let v=turn(vec2f(.026+h*.021,0.),TAU*f32(r)/18.);
    var q=mix(p,root,u)+vec3f(v.x,.0,v.y);
    var ink=vec3f(.007,.016,.023)*(.1+h);
    if r>18u {
        let phase=134.*h;
        let poll=stage.music[m.deck].melody[b];
        let spark=poll.y*.63*exp(-2.6*max(.0,poll.x-.15));
        let y=turn(vec2f(.12+.14*h+.28*spark,.02*side),phase+u*.28+t);
        let head=.034*vec3f(cos(u*21.),sin(u*21.),sin(u*9.));
        q=p+vec3f(y*u,.31*u+.41*h*u*u)+head*pow(u,7.);
        ink=gold*(.095+spark)*(.017+.46*pow(u,19.));
    }
    if r>61u {
        let life=fract(h+.052*m.flow);
        let dir=vec3f(4.*sin(h*52.),1.8+sin(h*11.),3.67*cos(h*27.));
        let petal=p+life*dir;
        let d=.01+.028*pow(seed(id+119u),3.);
        let a0=TAU*u*6.;
        q=petal+d*vec3f(sin(a0),cos(a0),sin(3.*u));
        ink=mix(vec3f(.14,.6,1.01),gold,h)*(.008+.052*pow(seed(id+31u),2.))*life*(1.-life)*3.;
    }
    return glow(q,ink*garden(m)*(1.-m.score.z*.5),m);
}
fn singing(id:u32,a:u32,m:Music)->Trace{
    let deck=m.deck;
    let u=f32(a)/512.;
    let bloom=smoothstep(.48,1.32,m.activity.z)*(.69+.3*smoothstep(.033,.081,m.power.w));
    let stripe=id/96u;
    let note=stage.music[deck].melody[stripe];
    let x=2.*u-1.;
    let activeNote=smoothstep(.22,1.,note.y)*exp(-2.43*max(0.,note.x-note.w));
    let q=f32(id%96u)/96.;
    let v=seed(3551u+id)-.5;
    let bass=stage.music[deck].bass[stripe];
    let t=m.flow;
    let h=seed(id*3u+128u);
    let echo=pulse(abs(x)*.25);
    let sound=stage.trace[a];
    let voice=vec3f(.5*(sound.x+sound.y),.5*(sound.x-sound.y),sound.z);
    let z=note.z*TAU;
    let wind=1.17*bass.z+.09*t+.47*v;
    let phase=6.*x+wind;
    let ring=.11+(.25+.55*note.y)*activeNote;
    let crest=.31*sin(phase+z)+.18*echo.x;
    let x0=2.*sin(z+f32(stripe)*.34)+.11*sin(1.65*t+seed(stripe));
    let ear=turn(vec2f(.28+.13*cos(5.*phase+note.x*3.)+.075*v,.24*q),phase);
    let bead=vec3f(x0+ear.x*ring,crest+ear.y*ring,.2+cos(z+phase)*ring-1.7*note.x);
    let cord=vec3f(4.45*x, .034*v+crest*.56+sin(x*35.+z+t)*.034, .81*cos(phase)+v);
    let flight=turn(vec2f(1.86*x, sin(x*7.16+z+.76*t)*.31+.53*v),.64*cos(z)+.37*sin(.14*t));
    let shell=vec3f(flight,.53*sin(1.94*phase)+.31*q+.19*activeNote);
    let cloud=vec3f(seed(id*149u+a),seed(id+a*391u),seed(id*3u+a*211u))-.5;
    var p=mix(cord,bead,smoothstep(.07,.28,q));
    p=mix(p,shell,bloom*.81)+voice*(.16+.32*abs(v))+.044*cloud*h;
    let amber=mix(vec3f(.025,.76,1.24),vec3f(.66,1.12,.011),h);
    let color=mix(amber,vec3f(1.22,.14,.66),bloom*h);
    let energy=mix(.004+.022*echo.x,.024*activeNote,smoothstep(.071,.32,q));
    return glow(p,color*energy*(.36+5.7*pow(h,5.))*m.score.w,m);
}
fn sparks(id:u32,a:u32,m:Music)->Trace{
    let g=id/96u;
    let deck=m.deck;
    let lower=id%4u<2u;
    let note=select(stage.music[deck].melody[g],stage.music[deck].body[g],lower);
    let age=note.x;
    let life=(1.-smoothstep(.28,1.39,age))*smoothstep(.0,.073,age+.006);
    if life*note.y<.03{return blank();}
    let h=seed(id);
    let v=f32(id%96u)/96.-.5;
    let u=f32(a)/512.;
    let t=m.flow;
    let z=TAU*note.z;
    let s=select(-1.,1.,g%2u==0u);
    let pos=vec3f(-s*(.24+.44*note.z+.46*age),-.71+.26*s+1.78*age,.47+.1*cos(z)-2.*age);
    let fall=vec3f(s*(1.19-.47*age), .41*s-.97*age+.31*sin(z),-.61+2.*age);
    let cycle=TAU*u;
    let bloom=sin(PI*u);
    let wave=stage.trace[a];
    let arc=cycle*(1.+round(3.*note.z));
    let length=.076+.26*note.y;
    let branch=vec3f(sin(arc+v-.1*t)*cos(cycle),1.88*sin(cycle+.24*v),
        .6*cos(arc-.11*t+v));
    let paper=vec3f(cos(cycle)*(.71+.2*v),sin(arc+v)*.68,sin(cycle));
    let p=select(pos,fall,lower)+length*(select(branch,paper,lower)+.084*wave.xyz);
    let gold=mix(vec3f(.85,.21,.01),vec3f(1.51,.83,.32),h);
    let luminous=select(gold,vec3f(.21,.62,1.14),lower);
    let weight=(.006+.13*pow(h,5.))*life*note.y;
    return glow(p,luminous*weight*(.52+.48*bloom)*m.score.x,m);
}
fn lanterns(id:u32,a:u32,m:Music)->Trace{
    let deck=m.deck;
    let b=id/96u;
    let n=stage.music[deck].melody[b];
    let age=n.x;
    let life=smoothstep(.02,.27,age)*smoothstep(.0,.77,2.13-age)*n.y;
    if life<=.013 {return blank();}
    let h=seed(id+165u);
    let r=seed(id+335u);
    let phase=TAU*r+.73*age;
    let u=f32(a)/512.;
    let t=.11*m.flow-1.;
    let opening=.35+.84*ocean(m);
    let x=.46*sin(t)+age*cos(phase)*(1.43+opening)+.21*sin(age*3.);
    let z=.24+h+.85*sin(phase)*age;
    let y=-.69+age*(.98+1.79*h)+.36*sin(phase)*age;
    let origin=vec3f(x,y,z);
    let d=(.001+.013*pow(h,5.))*(.42+1.57*opening);
    let ring=turn(vec2f(d,0.),u*TAU*4.);
    let p=origin+vec3f(ring,.02*sin(u*PI))+vec3f(-.073*cos(phase),-.11,.012)*u*u;
    let gold=mix(vec3f(.12,.49,1.36),vec3f(1.76,.91,.19),r);
    return glow(p,gold*life*(.002+.022*pow(h,3.))*(1.-u)*opening,m);
}
@vertex fn strand(@builtin(vertex_index) a:u32,@builtin(instance_index) instance:u32)->Trace{
    let id=instance%1536u;
    let m=music(instance/1536u);
    if id>=768u {
        if id%2u!=0u {return blank();}
        return flourish(id,a,m);
    }
    if id<60u && conductor(m)>.28 {return tendons(id,a,m);}
    if garden(m)>.53 && id%3u!=0u {return pollen(id,a,m);}
    if m.score.w>.08 && seed(id+221u)<m.score.w*(1.-lyric(m))*(1.-.87*silver(m)) {return frond(id,a,m);}
    if id%2u!=0u {return blank();}
    if lyric(m)*(m.score.x+m.score.w)*(1.-garden(m))>.35 {return lanterns(id,a,m);}
    if m.score.w*silver(m)>.19 {return singing(id,a,m);}
    if m.score.x*(1.-lyric(m))*(1.-wings(m))>.34 {return sparks(id,a,m);}
    if m.score.z>.05 && id%3u==0u && m.score.z*(1.-groove(m))>seed(id+1701u) {
        return bars((id/6u)*4u+(id/3u)%2u,a,m);
    }
    if m.score.z+m.score.y>.05 && groove(m)<.7 && m.score.z*fault(m)<.48 {return thread(id,a,m);}
    return blank();
}
@fragment fn light(t:Trace)->@location(0) vec4f{
    return vec4f(t.voltage,0.);
}

fn ripples(p:vec2f,t:f32)->vec2f{
    let dist=1./(.031+p.y);
    let q=vec2f(1.95*p.x,3.3)*dist;
    let undulate=cloud(q*vec2f(1.61,2.31)+vec2f(-t*.24,t*.071));
    let flow=cloud(q*vec2f(4.8,6.1)+undulate+vec2f(t*.105,t*.29));
    let wave=sin(11.*q.y+8.3*undulate+3.7*flow+.56*t);
    return vec2f(undulate-.5,.14*wave+.36*undulate+.22*flow-.29);
}
fn sky(p:vec2f,m:Music)->vec3f{
    let t=m.flow;
    let hot=flame(m);
    let blue=metal(m);
    let ring=vec2f(.32-.73*m.mark.x,-.01+.16*m.arc.w);
    let shift=turn(vec2f(p.x,1.14),-stage.view.z);
    let x=shift.x;
    let horizon=-.221;
    let water=max(0.,horizon-p.y);
    let y=p.y+water*2.;
    let ripple=dust(vec2f(floor(p.y*stage.view.y),31.));
    let q=vec2f(x+water*(ripple-.5)*2.,y+water*.78*(ripple-.5));
    let r=.137+.08*m.arc.x+.05*cos(.067*t);
    let d=length(q-ring);
    let eclipse=ring-vec2f(r*.52+.059*cos(.084*t),.042);
    let l=length(q-eclipse);
    let zenith=mix(vec3f(.013,.041,.095),vec3f(.005,.003,.05),smoothstep(-.18,.2,m.mark.x));
    let azur=mix(blue,.4*blue+.36*hot,.6);
    let air=exp(-2.1*max(0.,y-horizon));
    let clouds=cloud(q*vec2f(2.6,6.)-vec2f(.04*t,0.))*.63+cloud(q*vec2f(5.2,16.)-.01*t)*.31+cloud(q*vec2f(22.,60.))*.16;
    let fog=pow(max(0.,clouds),2.7);
    var field=zenith*(.64+.65*air)+azur*.23*air+(.48*hot+.092*blue)*exp(-1.8*d)*air;
    field+=mix(hot,vec3f(1.,.44,.11),.37)*(.066+.86*fog)*pow(air,1.2);
    field+=hot*.13*exp(-max(0.,d-r)*12.);
    let sun=mix(vec3f(1.68,.94,.43),vec3f(1.78,.07,.019),smoothstep(.3,1.,m.arc.x));
    field=mix(field,sun*(1.+.23*m.power.y),1.-smoothstep(r-.001,r+.001,d));
    let veil=(1.-smoothstep(r-.002,r+.002,l))*(1.-smoothstep(r-.0009,r+.001,d));
    field=mix(field,.005+.082*zenith+.04*hot*air,veil*.992);
    field+=sun*(.063+bridge(m)*.14)*exp(-abs(d-r)*470.);
    let shore=cloud(vec2f(.93*x+5.,.52))*.146+cloud(vec2f(8.*x,3.))*.035+cloud(vec2f(29.*x,4.))*.013;
    field=mix(field,vec3f(.007,.012,.029)+.014*hot*air,
        1.-smoothstep(horizon+shore-.086,horizon+shore-.081,y));
    field+=azur*.28*exp(-abs(y-horizon)*32.);
    if water>0. {
        let z=.24/(water+.002);
        let stripe=cloud(vec2f(20.*q.x+z*p.x,93.*water+.08*t))*.44+.56*ripple;
        let spot=1.-smoothstep(0.,.26,abs(ring.x-q.x));
        let kick=pulse(min(.6,water*.73));
        field*=.07+.89*stripe*stripe;
        field+=mix(azur,sun,spot)*(.19+spot*1.36+kick.y*.79)*pow(stripe,7.);
    }
    return field;
}

fn hall(p:vec2f,m:Music)->vec3f{
    let xz=turn(vec2f(p.x,1.14),-stage.view.z);
    let q=vec2f(xz.x,p.y);
    let h=length(q);
    let light=metal(m);
    let warm=flame(m);
    let dist=length(vec2f(q.x*1.5,q.y-.1));
    let lit=clamp(.08+.7*m.arc.z+.29*bridge(m),0.,1.);
    let beat=pulse(.076*dist);
    let glow=exp(-4.9*dist);
    let slit=.009+.009*m.arc.y+.024*m.arc.z;
    let gate=smoothstep(.012,.4,1.-abs(q.y))*(1.-smoothstep(slit,slit+.001,abs(q.x)))*(.3+1.47*beat.w);
    let hue=mix(warm,light,smoothstep(.14,.88,m.mark.z));
    let aureole=pow(.5+.5*sin(48.*atan2(q.x,q.y+.0001)+.42*m.flow),28.);
    return hue*(glow*(.16+.06*aureole)+gate*.76)*lit+.018*light*exp(-2.*h)+warm*.21*beat.z*glow;
}

fn sampleFilm(uv:vec2f,deck:u32)->vec4f{
    return textureSampleLevel(radiance,optics,uv,i32(deck),0.);
}

fn choir(p:vec2f,m:Music)->vec3f{
    let t=m.flow*.083;
    let mv=turn(vec2f(p.x,1.14),-stage.view.z);
    let sea=max(0.,-.234-p.y);
    let wave=ripples(vec2f(mv.x,sea),m.flow);
    let spec=clamp(.3+.21*dust(vec2f(floor(p.y*stage.view.y),8.))+.98*wave.y+.29*wave.x,0.,1.);
    let x=mv.x+sea*(spec-.5)*.57;
    let y=p.y+sea*(2.+wave.y);
    let warmth=smoothstep(-.22,.13,m.mark.x);
    let glow=mix(vec3f(1.44,.15,.039),vec3f(1.41,.3,.026),warmth);
    let ray=vec3f(1.41,.84,.39);
    let line=.34*sin(.79*t);
    let gap=.003+.019*bridge(m)+.066*m.arc.x*m.arc.x;
    let slit=abs(x-.13*sin(.71*t)+line*y);
    let veil=exp(-2.5*max(0.,.16-y));
    let vapour=cloud(vec2f(x*7.,y*3.)+t*.22)*.57+cloud(vec2f(x*15.-t*.21,y*7.))*.32+cloud(vec2f(x*33.,y*12.)+t*.68)*.18;
    let beam=exp(-slit/(gap+.004));
    let air=exp(-slit*5.4)*(.09+.63*vapour);
    let fire=.065+.46*m.arc.x+.4*bridge(m);
    let light=ray*beam*veil*(1.6+.56*vapour);
    let floorLight=.28*exp(-52.*abs(y+.235))*glow;
    let distant=vec3f(.042,.024,.135)*pow(vapour,1.5);
    let holes=pow(.5+.5*cos(21.*atan2(x-line,.71-y)+2.3*cloud(p*6.)),7.);
    let shaft=ray*.31*exp(-3.7*abs(x-line))*(.06+holes)*vapour;
    let night=ocean(m);
    let stars=dust(floor(vec2f(x,y)*328.));
    let spark=step(.995,stars)*pow(stars,460.)*vec3f(.56,.91,1.26);
    let skyBlue=mix(vec3f(.006,.015,.071),vec3f(.085,.221,.382),1.-smoothstep(-.16,.39,y));
    let path=pow(max(.0,1.-abs(y-.07+.14*sin(3.*x+t))),6.);
    let spume=vec3f(.068,.316,.426)*path*vapour*(.61+.47*bridge(m));
    let dusk=skyBlue*pow(vapour+.14,2.)+spume+spark;
    let exhale=(light+shaft)*(.97-.83*night)+dusk*night+glow*air*fire+distant+floorLight;
    return exhale*select(1.,.041+pow(spec,3.)*.74,sea>0.);
}

fn performance(point:vec2f,deck:u32)->vec3f{
    let m=music(deck);
    let f=m.score;
    let size=stage.view.xy;
    let uv=vec2f(point.x*size.y/size.x,-point.y)+.5;
    let px=1./size;
    var field=vec3f(.001,.0011,.0024);
    let flight=wings(m);
    let air=f.x*flight+f.z*flight*(.11+.26*chimes(m));
    if air>.001 {field+=sky(point,m)*air;}
    let still=(f.x*(1.-flight)+f.w*lyric(m))*(1.-garden(m))*(1.-groove(m))*(1.-vault(m));
    if garden(m)>.001 {
        let q=point;
        let v=.27+.64*cloud(q*vec2f(3.,4.)+m.flow*.034)+.13*cloud(q*16.-m.flow*.074);
        let sun=vec2f(.38+.24*m.mark.x,.51);
        let d=length(q-sun);
        let angle=atan2(q.x-sun.x,q.y-sun.y);
        let light=pow(max(.0,.5+.5*cos(angle*61.+m.flow*.17)),13.);
        let mist=vec3f(.011,.089,.105)*.49*v*v+vec3f(.6,.31,.214)*exp(-d*4.)*(v+.12*light);
        field+=garden(m)*(f.x+f.w)*mist;
    }
    if still>.001 {field+=choir(point,m)*still;}
    if f.z>.001 {field+=hall(point,m)*f.z*(1.-max(max(groove(m),vault(m)),max(flight,garden(m))));}
    let cathedral=vault(m)*(1.-f.w);
    if cathedral>.001 {
        let c=cloud(point*vec2f(3.,5.)+.034*m.flow)+.51*cloud(point*vec2f(12.,18.)-.03*m.flow);
        let x=point.x;
        let bank=-.18;
        let horizon=bank+.167*cloud(vec2f(4.71*x,.1))+.071*cloud(vec2f(12.2*x,41.))+.081*cloud(vec2f(x*39.,1.4));
        let height=point.y+2.*max(.0,bank-point.y);
        let p=vec2f(x,height);
        let day=vec2f(.28*sign(m.mark.x-m.mark.y),.16);
        let halo=exp(-3.96*length(p-day));
        let glow=vec3f(.41,.53,.68)*(.29+.6*m.power.y);
        let dim=vec3f(.018,.054,.095);
        let sun=(1.-smoothstep(.085,.087,length(p-day)))*(1.-f.z);
        let fog=glow*halo*(.69+c)+dim*c*c+sun*vec3f(1.2,.71,.28);
        let dark=mix(vec3f(.009,.013,.044),vec3f(.082,.13,.16),.47*halo);
        let valley=mix(dark,fog,smoothstep(horizon-.094,horizon-.091,height));
        let distance=exp(-20.*abs(point.y-bank));
        let edge=step(point.y,bank);
        let floorColor=valley*(1.-edge*(.94-.26*dust(floor(point*size.y))));
        field+=cathedral*(floorColor+flame(m)*.22*distance)*(1.-f.z*.85);
    }
    let top=max(0.,1.-length(point-vec2f(-.19,.39)));
    field+=f.w*(1.-lyric(m))*vec3f(.004,.071,.094)*top*top*(.18+.38*cloud(point*vec2f(8.,2.)+m.flow*.052));
    let city=street(m);
    if city>.001 {
        let center=.13*sin(.24*m.flow);
        let d=abs(point.x-center);
        let red=vec3f(1.27,.018,.043);
        let glow=vec3f(.026,.34,.94);
        let sky=glow*.062*exp(-4.*abs(point.y))+.048*red*exp(-3.*d);
        let light=glow*exp(-9.*length(point-vec2f(center,.03)));
        let y=max(.0,-point.y);
        let lanes=exp(-128.*abs(.84*y-d))*(.14+.51*m.power.y);
        let road=(red*.61+.34*glow)*step(.03,y)*lanes;
        field=mix(field,sky+light+road,city);
    }
    let ridge=fault(m);
    field*=1.-ridge;
    let g=sampleFilm(uv,deck);
    let shift=px*point*(.55+.69*f.w);
    let body=vec3f(sampleFilm(uv+shift,deck).r,g.g,sampleFilm(uv-shift,deck).b);
    var bloom=vec3f(0.);
    var dir=vec2f(.606,.795);
    for(var j=0;j<19;j++){
        let n=f32(j)/19.;
        bloom+=sampleFilm(uv+dir*px*(1.5+n*n*31.),deck).rgb*(1.-.7*n);
        dir=vec2f(-.73737*dir.x-.67549*dir.y,.67549*dir.x-.73737*dir.y);
    }
    let busy=stage.parts[deck].drums.w;
    let exposure=.9+.2*f.x+.37*f.w;
    let waterline=mix(-.234,-.221,flight);
    let below=waterline-point.y;
    let lake=air+(1.-garden(m))*lyric(m)*(f.x+f.w);
    if below>.0 && lake>.001 {
        let wave=ripples(vec2f(point.x,below),m.flow);
        let disturbance=wave.y*.56+.19*pulse(.099+below*.441).x;
        let q=vec2f(point.x+below*.55*wave.x, waterline+below*(1.14+disturbance)+.011*wave.y);
        let uv2=q*vec2f(size.y/size.x,-1.)+.5;
        let echo=sampleFilm(uv2,deck);
        field+=lake*(echo.rgb+vec3f(.062,.046,.027))*(.08+pow(max(0.,.49+wave.y),3.)*.92);
        field+=mix(vec3f(.29,.52,.73),vec3f(1.,.47,.16),flight)*lake*1.55*pow(max(0.,.45+wave.y+.33*wave.x),12.);
    }
    let raw=(field*(1.-g.a)+body*(1.19+.37*f.y)+bloom*.026)*exposure;
    let gate=smoothstep(.0,.17,busy);
    let grain=dust(floor(point*size.y))-.5;
    let film=1.-exp(-raw*(1.27+.11*grain));
    let print=smoothstep(.60,.94,m.memory)*cut(m)*f.y;
    let paper=vec3f(.94,.91,.84)*exp(-sqrt(raw.brr+.09*raw.rgb)*5.03);
    let copper=garden(m)*f.z*(1.-smoothstep(.12,.32,m.phrase.z));
    let ink=max(copper,smoothstep(.71,.92,m.memory)*ridge*fast(m)*f.z);
    let crease=.093+.735*uv.x+.035*sin(23.*point.y)+.054*film.g;
    let relief=mix(paper,vec3f(1.,.97,.87)*exp(-raw.brr*2.2-raw.rrg*.9),copper);
    let finalColor=mix(film,relief,smoothstep(crease-.043,crease+.043,max(print,ink)));
    return max(vec3f(0.),finalColor*(1.-.34*dot(point,point))+.006*grain)*gate;
}

fn scene(point:vec2f,weights:vec2f)->vec3f {
    var a=vec3f(0.);
    var b=vec3f(0.);
    if weights.x>.0 {a=performance(point,0u);}
    if weights.y>.0 {b=performance(point,1u);}
    let band=smoothstep(-.32,.32,point.y);
    let difference=stage.decks[1].mixer.zw-stage.decks[0].mixer.zw;
    let eq=clamp(mix(difference.x,difference.y,band),-1.,1.);
    let width=point.x*stage.view.y/stage.view.x;
    let overlap=4.*weights.x*weights.y;
    let ink=dot(b-a,vec3f(.21,.72,.07));
    let key=weights.y+overlap*(.47*width+.12*eq+.14*ink);
    let mixPoint=mix(weights.y,smoothstep(.18,.82,key),.86*overlap);
    return mix(a,b,mixPoint);
}
