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
    let rise=smoothstep(.62,.96,m.score.z)*smoothstep(.29,.68,m.arc.x)*(1.-.74*wings(m))*(1.-.93*storm(m))*(1.-.87*street(m))*(1.-.94*fault(m)*visage(m));
    let earlier=mix(m.bow.xy,m.story.zw,reprise);
    let yaw=stage.view.z+m.yaw+(1.-m.written)*rise*phase*(.21+.47*reprise)*sin(.18*m.flow+.34*earlier.x);
    var point=p;
    if m.form==BOTANY && m.lens.x>1.13 {
        let visit=smoothstep(1.13,2.23,m.lens.x)*m.score.x*smoothstep(.05,.34,m.lens.y);
        let firstBud=stem(0u,m);
        point-=vec3f(firstBud.xy,0.)*visit;
        point.z+=visit*(.78-.49*firstBud.z);
    }
    let v=turn(point.xz,yaw);
    let pitch=(1.-m.written)*rise*(.09+.28*reprise)*phase*sin(m.flow*.13+.31*earlier.y);
    let up=turn(vec2f(point.y,v.y),pitch);
    let z=up.y-(1.-m.written)*.85*phase*phase*rise*reprise;
    let water=select(.0,-.234*(4.35-z)/1.135,m.form==SEA);
    let y=(up.x-water)*m.lens.x+water;
    return vec3f(v.x*m.lens.x,y,z);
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
    form:u32,
    tone:vec4f,
    bow:vec4f,
    story:vec4f,
    cue:vec4f,
    words:vec4f,
    written:f32,
    yaw:f32,
    lens:vec4f,
    lead:vec4f,
}
fn music(deck:u32)->Music {
    let parts=stage.parts[deck];
    let p=stage.decks[deck];
    let sharp=parts.focus*parts.focus*parts.focus;
    let cue=stage.direction[deck];
    let path=stage.trajectory[deck].path;
    let story=stage.trajectory[deck].story;
    let formAt=mix(cue.previous,cue.next,cue.motion.x);
    let shot=stage.shot[deck];
    var m=Music(sharp/max(.0001,dot(sharp,vec4f(1.))),stage.music[deck].power,
        parts.arc,parts.identity,p.shape,p.change.y,p.clock.w,p.mixer.y,
        stage.music[deck].character,p.clock.z,stage.activity[deck],deck,
        form(stage.music[deck].character,parts.identity),
        stage.trajectory[deck].tone,path,story,formAt,stage.lyrics[deck].timing,
        .0,.0,vec4f(1.,1.,1.,0.),vec4f(1.));
    if shot.cue.x>.5 {
        m.form=u32(shot.cue.x)-1u;
        m.written=1.;
        m.score=shot.act;
        m.yaw=shot.cue.y;
        m.lens=shot.image;
        m.lead=shot.lead;
        m.tone.z*=shot.lead.x;
        m.tone.w*=shot.lead.y;
        if m.form==SEA {
            m.score=vec4f(shot.act.x+shot.act.y,.0,.0,shot.act.z+shot.act.w);
        }
        if m.form==BOTANY {
            m.phrase.z=mix(m.phrase.z,smoothstep(.13,.34,m.phrase.z),shot.act.z);
        }
        if m.form==THREAD {
            m.score=select(vec4f(0.,1.,0.,0.),vec4f(0.,0.,1.,0.),shot.act.z+shot.act.w>.5);
        }
        return m;
    }
    // A vocal pickup cuts straight to the biting downbeat. The two meshes
    // have different topology, so the intervening poses have no physical shape.
    if cut(m)>.71 && street(m)<.44 && parts.focus.z>.009 && parts.arc.z>.56 {
        m.score=vec4f(.0,.0,1.,.0);
    }
    if m.form==SEA {
        m.score=vec4f(m.score.x+m.score.y,.0,.0,m.score.z+m.score.w);
    }else if m.form==FLIGHT || m.form==TIDE {
        m.score=vec4f(1.-m.score.z,.0,m.score.z,.0);
    }
    return m;
}

fn history(deck:u32,age:f32)->vec4f {
    let q=clamp(age*25.,.0,62.999);
    return mix(stage.trajectory[deck].trail[u32(q)],stage.trajectory[deck].trail[u32(q)+1u],fract(q));
}

fn pulse(m:Music,seconds:f32)->vec4f {
    let q=clamp(seconds*50.,0.,62.99);
    return min(vec4f(1.),mix(stage.strikes[m.deck][u32(q)],stage.strikes[m.deck][u32(q)+1u],fract(q)));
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
// Flux, high-band level, stereo width and sub level are record-wide means.
// The first two identity coordinates are a circular pitch profile. The last
// two measure how tightly the lows and highs lock to the grid. Pick one
// physical construction for a record, then phrase and play its parts below.
const SEA=0u;
const BOTANY=1u;
const THREAD=2u;
const FLIGHT=3u;
const ALLOY=4u;
const MARQUEE=5u;
const IRIS=6u;
const NIGHT=7u;
const PORTRAIT=8u;
const PRISM=9u;
const TIDE=10u;

fn form(sound:vec4f,identity:vec4f)->u32 {
    let flux=sound.x;
    let treble=sound.y;
    let width=sound.z;
    let pitch=length(identity.xy);
    if flux+treble<.25 && treble<.055 {return select(SEA,BOTANY,width>.41);}
    if flux>.31 && (width<.28 || (identity.w>.59 && width<.34)) {return NIGHT;}
    if flux>.34 && identity.w>.34 {return THREAD;}
    if identity.w>.32 && identity.z<.62 && treble>.046 && flux<.34 {return PORTRAIT;}
    if width>.415 && treble>.043 && flux<.32 && pitch<.32 {return IRIS;}
    if flux<.3 && identity.z>.31 && (pitch>.19 || identity.z>.64) && treble<.077 {return MARQUEE;}
    if treble<.059 && (width>.39 || pitch>.31) {return FLIGHT;}
    if treble>.067 || (treble>.056 && width>.36) {return ALLOY;}
    if treble>.046 {return PRISM;}
    return TIDE;
}
fn lyric(m:Music)->f32 {return f32(m.form==SEA || m.form==BOTANY);}
fn garden(m:Music)->f32 {return f32(m.form==BOTANY);}
fn cut(m:Music)->f32 {return f32(m.form==THREAD);}
fn wings(m:Music)->f32 {return f32(m.form==FLIGHT);}
fn fast(m:Music)->f32 {return f32(m.form==PORTRAIT);}
fn silver(m:Music)->f32 {return f32(m.form==ALLOY);}
fn groove(m:Music)->f32 {return f32(m.form==MARQUEE);}
fn vault(m:Music)->f32 {return f32(m.form==IRIS);}
fn street(m:Music)->f32 {return f32(m.form==NIGHT);}
fn fault(m:Music)->f32 {return f32(m.form==PRISM || m.form==PORTRAIT);}
fn duet(m:Music)->f32 {return f32(m.form==TIDE);}

fn exchange(m:Music)->f32 {
    return smoothstep(3.45,5.1,m.activity.w)*smoothstep(1.69,3.17,m.activity.z);
}
fn storm(m:Music)->f32{
    return duet(m)*smoothstep(.33,.62,m.phrase.y)*m.score.z;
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
    @location(4) material:vec4f,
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
    let reprise=attack*exit*smoothstep(.282,.493,cue.y)*smoothstep(.1,1.,live-cue.z);
    let shot=stage.shot[deck];
    return select(reprise,max(reprise,shot.act.w),shot.cue.x==f32(THREAD+1u));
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
    let t=m.flow;
    let k=f32(b);
    let r=seed(23u*b+8u);
    let path=history(m.deck,min(2.,.21*k+.09));
    let wind=.21*sin(.083*t+.84*k)+.23*path.x;
    let drift=.5+.5*cos(.114*t-.86);
    let opening=1.-smoothstep(.17,1.42,m.bow.w);
    let first=vec3f(-1.27+.47*sin(.146*t)+.47*opening,-.51+.63*smoothstep(.17,5.2,t)+.27*cos(.103*t),.043+1.17*drift+.93*opening);
    let second=vec3f(1.71+.69*sin(.102*t+1.83),-.81+.27*smoothstep(2.17,9.8,t)+.52*cos(.166*t),.03-2.54*drift);
    let over=vec3f(2.43*(k-4.5),.84*cos(4.*k)-2.68+2.53*r,-3.11-4.94*r);
    let start=select(over,select(first,second,b==1u),b<2u);
    let mass=smoothstep(.38,.86,m.arc.x);
    return start+vec3f(wind,.37*mass+.16*path.y,.39*mass+.24*path.z);
}
fn stalk(top:vec3f,u:f32,k:f32,t:f32)->vec3f{
    let x=.36*sin(u*5.+.24*t+.32*k)*sin(PI*u);
    return top+vec3f(x+u*(.23+.61*sin(3.*k)),-4.41*u,.71*u*sin(k+.21*t+u*2.));
}
fn foliage(b:u32,j:u32,u:f32,h:f32,m:Music)->Facet {
    let k=f32(b);
    let top=stem(b,m);
    let t=m.flow;
    let alpha=(f32(j%16u)+h)/16.;
    let phi=TAU*alpha;
    let tip=stalk(top,u,k,t);
    let gold=vec3f(1.44,.84,.17);
    let green=vec3f(.002,.031,.027);
    if j<16u {
        let tube=vec3f(cos(phi),0.,sin(phi))*(.022+.017*u+.052*exp(-u*31.));
        return Facet(tip+tube,green,vec3f(.36,.061,.31));
    }
    let side=select(1.,-1.,j>=32u);
    let k0=.16+.063*sin(5.*k)+.07*side;
    let base=stalk(top,k0,k,t);
    let vein=2.*alpha-1.;
    let span=sin(PI*u)*(.17+.059*sin(k));
    let strength=band(m.deck,u32(4.+k),.25*u);
    let tilt=.23+.37*strength;
    let lift=sin(PI*u*.79)*tilt;
    let x=1.39*side*u;
    let y=lift-.44*u+span*vein;
    let z=span*.51*abs(vein)-.27*sin(PI*u)-.55*u*cos(k+.11*t);
    let leaf=turn(vec2f(x,z),.67*side*sin(k+.05*t)+.42);
    let edge=pow(abs(vein),9.);
    let central=pow(1.-abs(vein),17.);
    let ink=green*(.76+.44*vein)+gold*(.019*edge+.043*central)*(.44+strength);
    return Facet(base+vec3f(leaf.x,y,leaf.y),ink,vec3f(.33,.23+.17*lift,.2));
}
fn emergence(m:Music)->f32 {
    let choir=smoothstep(.51,1.,m.arc.x);
    let visit=smoothstep(.47,1.52,m.activity.z+.46*m.activity.w);
    let held=smoothstep(.044,.41,m.arc.y+.89*m.arc.z);
    let wing=clamp(.31*choir+.61*visit+.97*held+.61*m.score.w+m.score.z,.0,1.);
    return mix(wing,clamp(m.score.w+m.score.z+.32*m.score.y,.0,1.),m.written);
}
fn luna(id:u32,u:f32,h:f32,m:Music)->Facet {
    let s=select(-1.,1.,(id%512u)>=256u);
    let k=id%256u;
    let t=m.flow;
    let flying=emergence(m);
    let torn=m.score.z*(1.-smoothstep(.21,.38,m.phrase.z));
    let joy=m.score.z-torn;
    let flutter=rhythm(m.deck,.021);
    let stretch=smoothstep(.0,.91,flying);
    let arrival=mix(.49,.082+.61*m.lens.y,m.written);
    let reach=clamp(arrival*m.score.w+max(.87*m.arc.y+.78*m.arc.z,.91*m.score.z),.0,1.);
    let open=clamp(.24+.67*bridge(m)+.29*flutter.z,.0,1.);
    let x=(.79*m.bow.x+.11*sin(.29*t))*(1.-reach)+.079*m.bow.x;
    let y=.36*(1.-reach)+.28*m.bow.y*(1.-m.score.z)-.024*reach+.061*m.bow.y;
    let pos=vec3f(x,y,1.59+.14*cos(t*.24)-.12*torn);
    let cant=.46*m.bow.x-.22*m.bow.y;
    let pressure=smoothstep(.028,.096,m.power.w);
    let foldBeat=torn*(1.-pressure)*(1.-smoothstep(.72,.94,m.arc.z));
    let roll=mix(cant,.081*sin(.49*t),reach)+joy*.27*sin(PI*m.progress)*sin(.92*t);
    let bank=.43*cos(.49*t)*(1.-reach)+.37*joy*sin(TAU*m.progress);
    let size=(.13+.56*reach+.009*m.score.z+.089*open-.047*joy-.09*torn)*stretch;
    let gold=vec3f(1.49,.54,.083);
    let blue=vec3f(.027,.72,.59);
    let sun=vec3f(1.44,.087,.012);
    let skin=mix(blue,sun,joy);
    let scale=mix(skin,vec3f(.12,.31,1.19),smoothstep(.52,.81,m.memory));
    var point=vec3f(0.);
    var ink=scale;
    var finish=vec3f(8.,open,torn);
    if id<512u {
        let fore=k<144u;
        let q=select((f32(k)-144.+h)/112.,(f32(k)+h)/144.,fore);
        let lane=u32(round(q*15.));
        let phase=.11*u+.21*q;
        let pitch=band(m.deck,4u+lane%9u,phase);
        let sheen=band(m.deck,12u+lane%4u,.28*u);
        let beat=band(m.deck,1u,.24*q);
        let gap=.087*sin(PI*q*8.)*q;
        let tip=exp(-abs(q-.755)*22.);
        let shoulder=pow(1.-q,9.);
        let sweep=PI*.48*q;
        let spanTop=vec2f(1.41+.37*sin(sweep*2.)-.44*q*q+gap-.27*shoulder,
            1.09-1.39*q+.114*sin(q*6.4)+.036*sin(17.*q));
        let spanLow=vec2f(.18+cos(1.55*q)*1.16+.057*sin(9.*PI*q),
            .071-1.04*sin(2.14*q)-.36*tip+.037*cos(q*41.));
        let extent=select(spanLow,spanTop,fore);
        let radius=select(.083,.121,fore);
        let start=vec2f(.048,select(-.13,.059,fore)+.153*(1.-q));
        let on=sin(PI*u);
        let rib=sin(q*PI*15.);
        let fold=.025*on*abs(rib)+.195*on+.089*u*(1.-q);
        let edge=vec2f(.046*on*sin(.42*t+q*5.),.069*on+.051*u*sheen);
        let xy=mix(start,extent,u)+edge;
        let pull=history(m.deck,.18*u+.13*q);
        let flexion=.21*sin(2.7*t-.47*u-.45*q)+1.26*(m.bow.y-pull.y);
        let gust=flexion-.61*m.tone.z-.27*m.tone.w;
        let sweepIn=smoothstep(.12,.63,stage.parts[m.deck].voices.z);
        let pulseWing=sin(PI*u*.81)*(.23*sheen+.12*pitch)*sweepIn;
        let flex=sin(PI*min(.99,flutter.x*.67))*joy;
        let flap=mix(.83+gust,.17+.31*gust-.14*open+.14*flutter.w,reach)+.42*flex+.79*foldBeat+pulseWing;
        let shard=select((max(144u,k)-144u)/7u,k/9u,fore);
        let row=f32(shard)/15.;
        let snap=hammer(stage.music[m.deck].air[shard%8u],.086*u);
        let strike=hammer(stage.music[m.deck].melody[shard%8u],.21*u);
        let release=.26+.74*seed(83u+shard);
        let rattle=clamp(.71*flutter.w+.74*flutter.y+.41*sheen-.23,.0,1.17);
        let tear=torn*release*rattle;
        let angle=select(-1.,1.,fore)*(.17+.73*row);
        let reachOut=smoothstep(.0,.73,u);
        let slash=turn(xy,angle*tear+.45*strike*torn-.31*foldBeat);
        let radial=vec2f(slash.x,fold+radius+.39*beat*torn*reachOut);
        let curve=turn(radial,flap-.14*sheen-.057*pitch-.71*tear*(1.-row));
        let split=vec3f(s*(.61+.33*row),angle,.62*row)*tear*(.07+.93*reachOut);
        point=vec3f(s*curve.x,slash.y,curve.y-.22*u*u*q)+split;
        ink=mix(scale,gold,.24*pitch);
        let heat=.16+.53*sheen+.41*pitch+.23*open+joy*(.91*strike+.62*snap);
        finish=vec3f(select(8.1,8.,fore),heat,torn);
    }else if id<576u {
        let phi=TAU*(f32(id-512u)+h)/64.;
        let head=exp(-abs(u-.885)*19.);
        let chest=exp(-abs(u-.69)*8.);
        let r=pow(max(.0,sin(PI*u)),.6);
        let width=.069*r+.091*head+.043*chest+.007*r*cos(67.*u);
        point=vec3f(width*cos(phi),-.69+1.16*u,width*sin(phi)+.264);
        ink=mix(vec3f(.013,.006,.019),gold,.051+head*.41);
        finish=vec3f(8.2,open,torn);
    }else{
        let side=select(-1.,1.,id>=608u);
        let rank=f32(id%32u)+h;
        let phi=TAU*rank/32.;
        let d=(.009+.034*sin(PI*u))*cos(phi);
        let x=.037+.43*u*u+d;
        let y=.33+.61*u-.16*u*u*u-.019*cos(phi);
        point=vec3f(x*side,y,.27+.14*sin(PI*u)+.011*sin(phi));
        ink=mix(vec3f(.046,.048,.053),gold,.41*u);
        finish=vec3f(8.3,open,torn);
    }
    let xz=turn(point.xz,bank);
    let planar=turn(vec2f(xz.x,point.y),roll);
    return Facet(pos+vec3f(planar,xz.y)*size,ink,finish);
}
fn blossom(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let pos=stem(b,m);
    let k=f32(b);
    let rank=u32(round(q*15.));
    let mark=stage.music[deck].pattern[rank];
    let t=m.flow;
    let open=max(hymn(deck,.012*k+.1*u),.67*m.tone.z+.16*m.tone.y);
    let sap=band(deck,rank,.051*k+.26*u);
    let breath=band(deck,4u+(b%7u),.49*u+.053*k);
    let song=clamp(.13+open*.21+bridge(m)*.39+breath*.66,.0,1.);
    let impact=m.score.z;
    let bloom=impact*smoothstep(.2,.38,m.phrase.z);
    let tear=impact-bloom;
    let gold=band(deck,rank,1.07*q);
    let first=smoothstep(.075+.35*k,.53+.59*k,m.bow.w);
    let layer=f32(rank%3u);
    let height=.74+.14*layer+.13*s;
    let theta=q*TAU*5.745+select(.0,PI,s>0.)+.73*k+.074*t;
    let key=keyLight(deck,rank+3u*b);
    let curl=.12*sin(.34*t+11.*q+k)+.05*sin(14.*u+5.*q)*u*u;
    let spring=smoothstep(.0,1.,first*(.41+.65*song+.19*m.tone.y));
    let extent=.18+.63*spring+.12*layer+.11*mark.z+.13*gold;
    let bend=.14+.17*layer+spring*(.57+.58*u)+curl;
    let width=pow(max(0.,sin(PI*u)),.61)*(.086+.041*layer+.058*spring);
    let brush=v*width;
    let crest=.05*pow(abs(v),1.73)*sin(PI*u);
    let side=turn(vec2f(.026+u*extent*sin(bend),brush),theta+.16*sin(PI*u)+.19*u*spring);
    let y=u*height*cos(bend)+.21*sin(PI*u)+crest+.043*key*u;
    let blade=vec3f(side.x,y,side.y);
    let xy=turn(blade.xy,.11*sin(.18*t+k)+.15*cos(4.4*k));
    let yz=turn(vec2f(xy.y,blade.z),.49+.53*spring+.15*sin(.14*t+1.33*k));
    let size=select(.78,1.04,b<2u)*(.1+.96*first);
    let growth=pos+vec3f(xy.x,yz)*size;
    let unfolded=vec3f(xy.x,yz);
    let sheet=turn(unfolded.xy,.73*sap+1.1*gold+.28*(1.-cos(TAU*m.progress)));
    let whirl=turn(vec2f((.27+k*.21)*(.5+.83*gold),0.),2.4*k+.42*t);
    let ray=turn(vec2f(2.41+.49*song+.57*gold,0.),.785398*k+.19*t+.11*open);
    let orbit=vec3f(ray*vec2f(1.53,.933)+sheet*(1.08+1.11*sap),.89+.98*cos(.26*t+3.*k)+.69*unfolded.z);
    let corona=mix(vec3f(whirl+sheet*(1.23+.6*sap),1.22-.63*k+.66*unfolded.z),orbit,.86);
    let chip=floor(4.*q);
    let stroke=band(deck,rank,.46*u);
    let torn=turn(unfolded.xy,.57*s*stroke+1.04*sap);
    let shift=(1.11*gold+.35*stroke)*(u+.7*q);
    let shard=growth+vec3f(torn*shift,1.12*shift-.38)+
        vec3f((chip-2.)*.31*stroke,.29*sin(q*25.)*(1.+sap),.32*gold);
    let tunnel=vec3f(.0,.0,impact*2.14+.83*m.score.w);
    let shards=shard+vec3f(2.1*tear*sign(pos.x),.38*tear*sin(3.*k),-.44);
    let p=mix(mix(growth,corona,bloom),shards,tear)-tunnel;
    let rose=mix(vec3f(.38,.002,.026),vec3f(1.36,.089,.049),.44+.53*sin(theta+k));
    let blue=mix(vec3f(.004,.074,.51),vec3f(.014,.54,1.34),q*.96);
    let color=mix(rose,blue,clamp(smoothstep(-.11,.007,m.mark.y)+.04*sin(k),0.,1.));
    let lamina=pow(abs(v),3.);
    let core=mix(vec3f(1.14,.31,.018),color,smoothstep(.0,.31,u));
    let recapitulation=smoothstep(.49,.87,m.memory);
    let glass=mix(vec3f(.004,.12,.38),vec3f(.97,.043,.011),recapitulation);
    let pigment=mix(core,glass*(.13+1.33*gold+.29*key),.98*bloom);
    let light=.019+.19*open+.32*lamina+.38*pow(1.-u,6.)+.37*sap*sap+.22*key+.73*bloom*gold;
    return Facet(p,pigment*(.19+.69*first+.094*lamina),vec3f(2.11,light,.27+.36*layer));
}

fn chimes(m:Music)->f32 {
    return wings(m)*(1.-smoothstep(.553,.68,m.phrase.y));
}
fn murmur(m:Music)->f32 {
    return m.score.z*(wings(m)-chimes(m));
}
fn resonator(b:u32,m:Music)->vec4f{
    let d=m.deck;
    let strike=stage.music[d].melody[b];
    let wood=stage.music[d].body[b];
    let pearl=stage.music[d].air[b];
    let key=hammer(strike,0.)*smoothstep(.41,.88,strike.y);
    let push=hammer(wood,0.);
    let bright=hammer(pearl,0.);
    let swing=sin(strike.x*13.)*exp(-4.3*strike.x)*strike.y;
    let pluck=sin(wood.x*15.)*exp(-6.*wood.x)*wood.y;
    let voice=.93*key+.49*push+.27*bright;
    let k=f32(b);
    let t=m.flow;
    let height=.41+.56*sin(3.64*k+.23*t)+.19*cos(1.66*k-.32*t);
    let x=(k-3.5)*.92+.22*sin(.28*t+1.7*k)+.12*swing;
    let y=height+.21*swing-.3*pluck;
    let z=-.75+1.22*cos(2.15*k+.17*t)+.16*push;
    let answer=smoothstep(.37,.551,m.phrase.y);
    let theta=TAU*k/8.+.173*t;
    let wreath=turn(vec2f(1.31+.23*push,.0),theta);
    let swirl=vec3f(wreath*vec2f(1.81,.84),-.71+1.19*sin(theta*2.))+vec3f(.21*swing,.45-.31*pluck,.24*key);
    return vec4f(mix(vec3f(x,y,z),swirl,answer),min(1.44,voice));
}
fn bellScale(b:u32)->f32 {
    return .69+.33*seed(27u*b+1u);
}
fn boxKey(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet {
    let c=resonator(b,m);
    let lift=c.w;
    let k=f32(b);
    let ice=s<0.;
    let ping=hammer(stage.music[deck].melody[b],.1*u);
    let crack=hammer(stage.music[deck].body[b],.08*(1.-u));
    let sizzle=band(deck,u32(round(q*15.)),.29*u);
    let t=m.flow;
    let swing=.31*t+.69*k+.36*lift;
    let h=clamp(u,0.,1.);
    let a=TAU*(15.*q+.5)/16.+swing;
    let r=sin(PI*h);
    let rose=smoothstep(.0,.086,h)*(1.-smoothstep(.88,.99,h));
    let crystal=mix(.016+.31*min(1.,h*3.3),.28*max(0.,1.-2.*(h-.52)),step(.52,h));
    let cage=(.092+.32*r+.23*r*lift+.26*ping*r+.24*sizzle*r);
    let d=select(cage,crystal*(.91+.19*ping),ice);
    let rim=select(.0,1.,abs(fract(q*7.5)-.5)>.43);
    let neck=exp(-abs(.16-u)*53.)+exp(-abs(.85-u)*53.);
    let radius=d+.047*neck+.009*cos(PI*v)*rose;
    let span=select(.024+.012*rim+.015*ping,.5*d*.396,ice);
    let curve=select(a+.29*sin(4.31*h+TAU*q+.37*t)+h*(.52+.57*crack),a+.16*sin(12.566*h),ice);
    let shell=turn(vec2f(radius,span*v),curve);
    let height=select(.89,.72,ice)*(1.-2.*u);
    let xz=turn(shell,.19*cos(k+.17*t));
    let p=bellScale(b)*vec3f(xz.x,height,xz.y);
    let warm=vec3f(1.59,.57,.03);
    let ruby=vec3f(1.26,.063,.084);
    let aquamarine=vec3f(.021,.53,.71);
    let palette=mix(aquamarine,ruby,smoothstep(.24,.73,seed(b*29u+17u)));
    let color=mix(vec3f(.003,.019,.069),palette,.53+.34*cos(1.6*k));
    let ink=mix(color,warm,select(.71,.0,ice));
    let edge=.016+.073*pow(abs(v),7.);
    let hit=clamp(.78*lift+.71*ping+.34*crack+.08*sizzle,.0,1.56);
    return Facet(c.xyz+p,ink,vec3f(select(.72,.02,ice),hit+edge,rim+.48*neck));
}
fn suspension(b:u32,row:u32,u:f32,v:f32,m:Music)->Facet{
    let center=resonator(b,m);
    let scale=bellScale(b);
    let a=TAU*(f32(row%4u)+v)*.25;
    let lower=row>=8u;
    let sign=select(1.,-1.,lower);
    let tip=row%8u<4u;
    let brass=vec3f(1.38,.65,.098);
    let d=select(.0045, .099*pow(max(.0,sin(PI*u)),.71),tip);
    let height=select(select(.36,8.1,!lower),.24,tip);
    let y=sign*(.83+u*height);
    let p=vec3f(d*cos(a),y,d*sin(a))*scale;
    let warm=select(.26,.46+center.w,tip);
    return Facet(center.xyz+p,brass*warm,vec3f(.49,.22+.79*center.w,1.));
}

fn formation(b:u32,m:Music)->vec4f {
    let t=m.flow;
    let alt=clamp(.58+1.62*m.mark.x-.63*m.mark.y,.17,1.2);
    let k=f32(b);
    let lead=vec4f(1.73*sin(t*.121-2.45+.59*alt),
             .15+.31*sin(t*.21+1.83*alt),-.22+.31*cos(t*.093),.858+.081*cos(t*.113));
    let x=6.39*sin(.088*t+k*4.3);
    let flock=vec4f(x,1.64+1.77*sin(k*4.93+.124*t),-1.66-4.*seed(41u+b),.22+.29*seed(17u+b));
    let angle=k*2.39996+.28*t;
    let pulse=sin(m.progress*PI);
    let turnIn=smoothstep(.57,.84,m.memory);
    let orbit=turn(vec2f(2.16+.37*sin(k*3.64)-.69*pulse-.17*m.arc.z,.0),angle);
    let spiral=vec3f(orbit*vec2f(1.27,.72),1.43*cos(1.81*k+.27*t)-.81);
    let dive=vec3f(orbit*vec2f(.86,1.17),orbit.x*1.41-1.27);
    let free=vec4f(mix(spiral,dive,turnIn),.61+.23*sin(k*1.96));
    return mix(select(flock,lead,b==0u),free,murmur(m));
}
fn flightPoint(b:u32,p:vec3f,m:Music)->vec3f{
    let f=formation(b,m);
    let t=m.flow;
    let k=f32(b);
    let roll=.23+.32*sin(.141*t+2.12*k)+.2*m.turntable+murmur(m)*(.91*sin(k*2.39996+.28*t)+.51);
    let xy=turn(p.xy,roll);
    let xz=turn(vec2f(xy.x,p.z),-.24+.56*sin(k+.091*t));
    return f.xyz+vec3f(xz.x,xy.y,xz.y)*f.w;
}
fn feather(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let k=f32(b);
    let t=m.flow;
    let response=hymn(deck,q*.12+u*.08+.041*k);
    let strike=hammer(stage.music[deck].air[b],.13*q);
    let glide=.41*sin(.92*t+.63*k+.17*s-.73*q)+.19*m.arc.y+.72*response-.32*strike;
    let chord=band(deck,u32(round(15.*q)),.12*k+.18*u);
    let flare=glide+.33*s;
    let elbow=smoothstep(.36,.84,q);
    let backbone=sin(PI*q);
    let radius=q*(.94+.058*response+.08*elbow);
    let wrist=.071+.22*backbone-.48*elbow;
    let fold=cos(PI*q)*.36;
    let width=(.084+.044*backbone-.014*elbow)*pow(max(.0,sin(PI*u)),.71);
    let vane=width*v;
    let outer=u*(.14+.36*q+.18*elbow);
    let span=s*(radius+outer+.09*sin(PI*u)*q+vane);
    let shell=.54*abs(vane)+.14*abs(vane)*sin(PI*u);
    let camber=.14*backbone-.25*u*u*q+.18*sin(PI*u)+shell;
    let wing=turn(vec2f(span,camber),flare+.21*fold);
    let plume=.46+.23*backbone+.12*response-.16*q;
    let x=wrist-u*plume-.48*q*u*u+vane*.69;
    let y=wing.x+.093*u*q*sin(1.11*t-.61*q+k);
    let p=flightPoint(b,vec3f(x,y,wing.y+.18*backbone*u),m);
    let dark=vec3f(.0016,.0049,.019);
    let cream=vec3f(.99,.89,.72);
    let sunset=mix(vec3f(.67,.013,.002),vec3f(1.57,.21,.021),q);
    let pearl=mix(cream,vec3f(.11,.27,.38),.34+.33*sin(4.*q+.04*t));
    let zenith=smoothstep(.64,.85,u+.17*backbone);
    let red=smoothstep(.42,.57,q+.11*u+.14*s)*smoothstep(.36,.53,u);
    let primary=mix(dark,pearl,smoothstep(.14,.48,q+.19*u));
    let hue=mix(primary,sunset,red);
    let plumeColor=mix(hue,dark,.91*zenith*(1.-.52*response));
    let lift=chord*.37+.47*response+strike*(.39+1.21*q);
    return Facet(p,plumeColor,vec3f(2.46,lift,.27+.67*q));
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
fn showtime(m:Music)->f32 {
    return smoothstep(.31,.82,m.score.z+.83*m.score.w);
}
fn prism(l:f32)->vec3f {
    let honey=vec3f(1.73,.43,.002);
    let ruby=vec3f(1.47,.001,.187);
    let teal=vec3f(.001,.82,1.17);
    let deep=vec3f(.06,.001,.54);
    return mix(mix(ruby,honey,smoothstep(.0,.37,l)),mix(teal,deep,smoothstep(.67,1.,l)),smoothstep(.4,.57,l));
}
// The flare stays where its note was struck. The tail traces earlier
// positions of the same point, also on a seek or a loop.
fn comet(m:Music,age:f32,k:f32,spread:f32)->vec3f {
    let now=history(m.deck,age);
    let arc=history(m.deck,age+.11);
    let last=history(m.deck,age+.24);
    let line=.46*now+.37*arc+.17*last;
    let route=vec3f(1.89*line.x,.11+.91*line.y,-.037+.71*line.z);
    let angle=k*2.39996+1.18*line.y+.36*line.w;
    let orbit=turn(vec2f(.84+.163*k,.0),angle);
    let fan=vec3f(orbit*vec2f(1.51,.69)+.41*route.xy,-.92+.84*cos(angle*2.)+line.z);
    return mix(route,fan,spread);
}
fn constellationSize(m:Music)->f32 {
    let returnTrip=smoothstep(.61,.93,m.memory)*smoothstep(.0,.38,m.progress)*(1.-smoothstep(.72,.999,m.progress));
    return mix(returnTrip,m.score.w,m.written);
}
fn jewel(id:u32,u:f32,h:f32,m:Music)->Facet {
    let b=id/128u;
    let k=f32(b);
    let t=m.flow;
    let slot=f32(id%128u)+h;
    let p=slot/128.;
    let g=showtime(m);
    let rise=mix(smoothstep(.036,.24,m.arc.y+.71*m.arc.z),m.score.y,m.written);
    let reprise=smoothstep(.61,.93,m.memory);
    let color=prism(fract(.16*k+.38));
    let kick=hammer(stage.music[m.deck].bass[b],.0);
    let percussion=hammer(stage.music[m.deck].air[b],.0);
    let melody=hammer(stage.music[m.deck].melody[b],.0);
    let note=stage.music[m.deck].melody[b];
    let q=band(m.deck,3u+b,.057*k);
    let tone=keyLight(m.deck,b);
    let accent=.29*tone+.86*percussion+1.17*melody+.67*kick;
    let edge=p*10.;
    let corner=floor(edge);
    let a=PI*.2*corner+.5*PI;
    let b1=vec2f(cos(a),sin(a));
    let b2=vec2f(cos(a+.2*PI),sin(a+.2*PI));
    let polarity=step(.25,fract(corner*.5));
    let point=mix(b1*(1.-.56*polarity),b2*(.44+.56*polarity),fract(edge));
    let ring=TAU*u;
    let eye=select(.0,1.,b==0u);
    let size=.56+.091*k+.073*accent+.083*m.tone.w;
    let thick=.067+.018*q;
    let rim=point*(size+thick*cos(ring));
    let core=point*.42*(.52-.51*cos(ring));
    let winding=.29*m.bow.x-.42*m.bow.y+.047*reprise*k+.033*k*sin(.93*t);
    let clock=turn(mix(rim,core,eye),winding);
    let side=turn(vec2f(clock.x,.119*sin(ring)),.47*sin(.82*t+.34)+.11*melody);
    let spread=constellationSize(m);
    let offset=comet(m,.0,k,spread);
    let scale=mix(1.,.47+.21*accent,spread);
    let crown=offset+vec3f(side.x,clock.y,side.y-k*.161+.29)*scale;
    let size1=.56+.87*max(0.,note.y)*exp(-4.1*note.x);
    let spark=turn(point*(.19+.15*melody)*(1.-.37*cos(ring)),.46*t+.43*k);
    let x=(k-3.5)*.906;
    let route=history(m.deck,.071*k);
    let track=vec3f(.91*x+.43*route.x+spark.x*size1,.21+.48*route.y+spark.y*size1,.21+.087*sin(ring)+route.z);
    let preview=mix(track,vec3f(clock*(.27+.43*m.tone.w),side.y-k*.071),rise);
    let pos=mix(preview,crown,g);
    let hue=mix(color,vec3f(1.57,.41,.026),eye);
    let light=(.056+.49*accent+.11*q)*(.71+.29*size1);
    return Facet(pos,hue,vec3f(11.,light,k));
}
fn cascade(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let t=m.flow;
    let g=showtime(m);
    let k=f32(b);
    let j=u32(round(15.*q));
    let tone=keyLight(deck,j+4u*b);
    let energy=band(deck,j,.061*k+.66*u);
    let beat=hammer(stage.music[deck].bass[b],.61*u);
    let high=hammer(stage.music[deck].air[b],.64*u);
    let note=hammer(stage.music[deck].melody[b],.39*u);
    let tap=clamp(.23*beat+.86*note+.36*high+.61*energy,.0,1.54);
    let onset=mix(smoothstep(.036,.24,m.arc.y+.71*m.arc.z),m.score.y,m.written);
    let spread=constellationSize(m);
    let width=sin(PI*u);
    let age=u*(1.71+.074*k);
    let origin=comet(m,age,k,spread);
    let path=1.61*origin.y+.71*origin.x-4.49*u;
    let angle=.51*(3.5-k)+.094*s+.31*path+2.1*u;
    let fringe=(.026+.31*q+.071*v+.37*energy+.24*tap)*width;
    let plane=turn(vec2f(fringe,.046*s+.043*sin(PI*v)),angle);
    let x=origin.x+.43*sin(1.33*path)*s*width;
    let y=origin.y+plane.x+.11*s*width*sin(2.*path);
    let z=origin.z+plane.y-1.01-.093*k-u*(1.78+.11*k);
    let arm=vec3f(x,y,z);
    let spine=(q-.5)*.59+.14*s;
    let key=(k-3.5)*.916+.052*cos(PI*v);
    let impulse=.07*energy+.13*tap;
    let wave=(.009+impulse)*sin(t*1.91+q*4.68+k*.75+u*6.4)*sin(PI*u);
    let voice=(.11+.31*tone+.77*note+.34*energy)*(.49+q);
    let reach=history(deck,.071*k+1.47*u);
    let helix=1.11*k+4.6*u+1.37*reach.x;
    let wing=turn(vec2f(s*voice*(.12+.77*u),spine),helix);
    let chord=vec3f(.91*key+.43*reach.x+.91*wing.y,
        .21+.48*reach.y+.63*wing.x+wave,.053+reach.z+.41*wing.y-3.31*u);
    let current=history(deck,abs(2.*u-1.)*1.96);
    let noteHeight=.081+.31*current.y+.26*current.z;
    let gather=abs(u-.5);
    let bandage=turn(vec2f(s*(.007+.081*k+.16*q+.023*v),wave*2.6),6.4*current.x+10.*u);
    let beam=vec3f((u-.5)*9.,noteHeight+bandage.y*(.31+1.41*gather),.37*q+bandage.x-1.3);
    let pos=mix(mix(chord,beam,onset),arm,g);
    let tint=prism(fract(.131*k+.33));
    let dye=mix(tint,vec3f(1.,.89,1.46),(1.-g)*onset*.68);
    let light=(.078+tap+.64*tone)*mix(1.04,1.09-.91*u,g);
    return Facet(pos,dye,vec3f(11.5,light,q));
}

fn watcher(id:u32,u:f32,h:f32,m:Music)->Facet {
    let t=m.flow;
    let front=m.score.z;
    let present=m.score.w;
    let recurred=smoothstep(.52,.82,m.memory);
    let pulse=rhythm(m.deck,.016);
    let force=smoothstep(.176,.389,m.power.x);
    let metal=smoothstep(.081,.209,m.power.z);
    let wait=m.arc.y;
    let ice=vec3f(.001,.49,1.87);
    let lamp=vec3f(1.69,.057,.003);
    let hot=mix(ice,lamp,clamp(recurred+.4*present,.0,1.));
    let radius=.31+.18*metal+.18*present+.31*front;
    let snap=smoothstep(.31,.48,m.power.x);
    let shout=smoothstep(.128,.218,m.power.z);
    let reaction=.29*force+.63*snap+.17*pulse.x+.21*pulse.z;
    let flick=smoothstep(.61,.91,pulse.w);
    let aperture=mix(.46+.19*present+.16*metal-.31*wait,.012+reaction,front);
    let depth=-1.46+1.24*front+.56*present;
    let motion=.31*sin(.34*t);
    let center=vec3f(.0,.06+motion*(1.-front),depth);
    let gold=vec3f(1.57,.61,.026);
    if id<512u {
        let seg=(f32(id)+h)/512.;
        let j=id/32u;
        let note=stage.music[m.deck].melody[j%8u];
        let tone=band(m.deck,j,.22*u);
        let rattle=hammer(stage.music[m.deck].air[j%8u],.08*u);
        let glint=hammer(note,.21*u);
        let theta=seg*TAU+.1*t+.071*sin(9.*u+t*.41)+.29*front*flick;
        let ridge=.006*pow(.5+.5*sin(112.*theta+u*3.82),3.)*smoothstep(.37,.81,u);
        let r=2.04*u;
        let gaze=.27*sin(.85*t)+.27*(shout-.5)*front;
        let x=r*cos(theta)+gaze*(1.-u);
        let y=r*sin(theta)+(.122*cos(.61*t)+.14*m.arc.z)*(1.-u);
        let curve=.062+aperture*pow(max(.0,1.-x*x*.243),1.37);
        let centerY=.029*x*x;
        let pupil=.108+.087*snap-.069*flick+.024*pulse.z;
        let eye=vec3f(x,centerY+clamp(y,-curve,curve),.83*sqrt(max(.0,1.-u*u))+ridge);
        let charge=.27*tone+.96*glint+.93*rattle+.33*shout+.11*snap;
        let tint=mix(hot,gold,.038*metal+.14*glint);
        return Facet(center+eye*radius,tint,vec3f(12.,charge,pupil));
    }
    let s=select(-1.,1.,id>=768u);
    let r=(f32(id%256u)+h)/128.-1.;
    let step=(id%256u)/16u;
    let beat=band(m.deck,step,.113*u);
    let note=hammer(stage.music[m.deck].air[step%8u],.096*u);
    let plate=f32(step);
    let cap=pow(max(.0,1.-r*r),1.37);
    let y=cap*aperture;
    let x=2.03*r;
    let z=1.11-.64*r*r;
    let d=smoothstep(.0,.1,u);
    let blade=sin(PI*u);
    let pin=pow(abs(plate-7.5)/7.5,1.31);
    let base=vec3f(x,s*y,z);
    let crown=vec3f(x*(1.+.4*u)+.31*sign(r)*blade,
        s*(y+u*(.54+.31*beat+.19*note+.44*pin)+.081*blade),z-.87*u);
    let p=mix(base,crown,d);
    let flare=sin(PI*u);
    let teeth=front*smoothstep(.42,.79,u)*(.74*note+.36*shout)*force;
    let trim=vec3f(.61*r,sign(s)*(.37+.37*beat),.17*note)*teeth;
    let trimmed=vec3f(p.x,p.y+.12*r*r,p.z+.29*flare+.011*sin(26.*u))+trim;
    let color=mix(hot,gold,.16*beat);
    let voltage=smoothstep(.21,.86,beat+.27*pulse.x+.72*note)*mix(1.,.16+.84*force,front);
    return Facet(center+trimmed*radius,color,vec3f(12.5,voltage,plate));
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
    let pressure=smoothstep(.193,.329,m.power.x);
    let gap=1.-pressure;
    let index=floor(.5*k);
    let part=band(deck,j,.174*index+.113*u);
    let trigger=hammer(stage.music[m.deck].air[(j/2u+b)%8u],.11*q+.071*index);
    let horn=hammer(stage.music[m.deck].melody[b],.27*q);
    let pump=smoothstep(.31,.48,m.power.x);
    let hit=smoothstep(.15,.216,m.power.z);
    let arcAngle=-.19+1.16*q+.39*response.z+.19*index;
    let sweep=1.-cos(.5*PI*u);
    let lengthOut=1.84+1.37*(1.-q)+1.08*trigger+1.07*part;
    let bevel=(.039+.091*trigger+.041*part)*(.64+.74*sin(PI*u))*(1.-pow(u,4.));
    let fanOut=1.06*horn+.27*trigger+.47*hit-.64*pump;
    let feather=turn(vec2f(lengthOut*u,bevel*cos(PI*v)),arcAngle+fanOut-.42*sweep);
    let anchor=vec2f(1.61+.19*index+.31*q-.32*response.x,.18+.36*q+.14*index+.41*response.x);
    let reach=turn(anchor+feather+vec2f(2.23*gap,.0),.27*response.x+.12*swell-.152*index);
    let angel=vec2f(reach.x*s,face*reach.y);
    let spin=mix(arc,angel,leap);
    let charge=pressure*(.021+.18*part+1.24*trigger+.93*horn);
    let ice=mix(vec3f(.009,.28,1.31),vec3f(.19,.11,1.37),pitch);
    let fire=vec3f(1.61,.12,.004);
    let white=vec3f(.73,1.07,1.31);
    let hue=mix(ice,fire,smoothstep(.44,.96,m.memory));
    let blade=mix(mix(ice,fire,.5+.5*cos(.61*k+q*5.81+.2*t)),mix(hue,white,.33*part),leap);
    let seam=pow(max(.0,1.-abs(u-.13)),93.);
    let root=(1.-smoothstep(.0,.52,u));
    let shaft=pow(abs(sin(PI*v)),7.);
    let arcLight=(1.-.94*leap*gap);
    let pigment=blade*(.017+.19*root+.42*seam+.096*shaft+leap*charge*u)*(.33+key+.41*force)*arcLight;
    let light=(.23*seam+root*(.14+.61*key+.73*response.w)+leap*charge)*arcLight;
    let depth=-.37-1.02*index+u*(.74+1.17*pump-.36*q)+.12*sin(PI*v)+.56*trigger;
    return Facet(vec3f(spin,mix(spire.z,depth,leap)),pigment,vec3f(.81,light,.36+.73*force));
}
fn split(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music)->Facet{
    let k=f32(b);
    let t=m.flow*.11;
    let song=lyric(m);
    let echo=pulse(m,.071*k+.36*q);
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
    let hemline=sailScale(m)*(.28+.34*max(.0,s*sin(.11*m.flow-1.)));
    let fold=vec3f(s*(x+lifted*lifted*7.11+hemline*pow(1.-u,3.)),
        y+.33*sin(q*PI+2.*u+phi)-.052*v+3.78*lifted*lifted,z-.56*lifted);
    let opening=.49+abs(2.*u-1.)*.64+.59*sin(q*PI)-m.arc.y*.28;
    let plane=turn(vec2f(.31+.17*k+.15*v+opening+q*2.7+2.18*duet(m),(u-.5)*8.),s*(.32+.27*sin(phi))+.42*fall);
    let tower=vec3f(s*plane.x,plane.y,.65-k*.8+v*.21+.58*cos(3.*u+7.*q+phi));
    let lamp=mix(flame(m),vec3f(1.34,.33,.023),song);
    let back=mix(vec3f(.013,.004,.009),vec3f(.007,.012,.048),song);
    let lit=.016+.29*pow(1.-q,8.)*(.15+breath)*(.4+.6*abs(cos(phi+8.*u)));
    let trim=.16*pow(abs(v),19.);
    let fringe=smoothstep(.015,.022,u)-smoothstep(.024,.031,u);
    let lace=.5+.5*cos(31.4*q+u*58.+1.54*v);
    let gold=vec3f(.93,.42,.061)*fringe*(.33+.56*lace)*(.18+1.37*echo.z);
    let ink=back+lamp*(lit+trim*.23)*(.27+.74*u)+song*gold;
    let velvet=vec3f(.001,.002,.011)+vec3f(.021,.063,.093)*(.19+.49*q)*lit;
    let thread=vec3f(.68,.28,.019)*pow(abs(v),26.)*(.02+.14*echo.z)*pow(1.-q,4.);
    return Facet(mix(tower,fold,song),mix(ink,velvet+thread,duet(m)),vec3f(.64,.19+.19*echo.z,.049+.06*echo.y));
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
        let distance=3.19+q*13.41+.49*sin(k*8.9);
        let height=(1.04+5.47*d*d+1.31*density+.18*level+.14*hit.z)*(.27+.73*presence);
        let shift=.51*sin(.24*t+.075*depth);
        let x=s*distance+base.x+shift;
        let noise=sin(261.*u+1.78*t)+sin(152.*u+8.*q-.63*t);
        let murk=select(.0,.23*h*noise,u<.5);
        let p=vec3f(x+murk,(2.*u-1.)*height-1.27,depth+base.y+.11*cos(4.5*q));
        let bridge=smoothstep(.6,.87,m.memory)*m.score.z;
        let arc=vec2f(6.74+.64*q+base.x-u*height*.392,base.y+.17*level);
        let start=vec2f(max(2.89,s*p.x),p.y);
        let tilt=.083*m.score.z*(.51+level)+.071*m.arc.y;
        let angle=PI*(q-.5)+.24*sin(.19*t)+.15*s;
        let bank=turn(mix(start,arc,bridge),mix(tilt,angle,bridge));
        let block=vec3f(s*bank.x,bank.y,mix(p.z,depth-2.11+.33*s*level,bridge));
        let night=vec3f(.002,.008,.034);
        let neon=mix(vec3f(.019,.45,1.62),vec3f(1.74,.026,.19),smoothstep(.39,.6,d));
        let flare=smoothstep(.85,.98,h)+.17*level+.12*hit.z;
        let paint=mix(night,neon,clamp(.064+flare*.29,.0,1.))*presence;
        let light=(.12*press+.28*level+.26*hit.y+.28*hit.w)*presence;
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

fn visage(m:Music)->f32 {
    let phrasing=smoothstep(1.97,2.79,m.activity.z);
    let singing=smoothstep(.068,.57,stage.parts[m.deck].voices.y);
    let lead=smoothstep(.38,.73,fast(m));
    return lead*max(.59*phrasing,singing);
}
fn bell(x:f32)->f32 {
    return exp(-x*x);
}
fn portrait(id:u32,u:f32,h:f32,m:Music)->Facet {
    let level=(f32(id/4u)+h)/256.;
    let slice=id/4u;
    let t=m.flow;
    let phi=((f32(id%4u)+u)*.5-1.)*PI;
    let s=sin(phi);
    let front=cos(phi);
    let mask=smoothstep(.09,.79,front);
    let weight=visage(m);
    let bands=stage.parts[m.deck].voices;
    let voice=smoothstep(.12,.81,bands.y);
    let jawMove=voice*smoothstep(.123,.203,m.power.z);
    let y=level*2.13-1.;
    let skull=sqrt(max(.0,1.-pow((y-.065)/1.065,2.)));
    let taper=1.-smoothstep(-.99,-.22,y);
    let width=(.774-.147*taper)*skull;
    let x=width*s;
    let a=abs(x);
    let jaw=.55*pow(taper,2.);
    let z=jaw+skull*front*(.927-.21*taper);
    let plane=.789-.061*taper-.61*x*x;
    let forehead=mix(z,mix(plane,z,smoothstep(.31,.8,y)),mask*smoothstep(-.99,-.78,y));
    let cheek=.067*bell((a-.424)*4.51)*bell((y+.14)*5.);
    let orbit=bell((a-.321)*4.93);
    let curve=(a-.298);
    let eyeLine=y-.087-.096*curve;
    let brow=.067*orbit*bell((eyeLine-.151+curve*curve*1.52)*11.);
    let socket=-.136*orbit*bell((eyeLine-.027)*8.);
    let lens=.083*bell(curve*6.47)*bell(eyeLine*12.);
    let crease=eyeLine+.032-.71*curve*curve;
    let lid=.011*bell((crease-.017)*97.)-.035*bell(crease*96.);
    let eye=socket+brow+lens+lid*bell(curve*6.2);
    let bridge=.146*bell(9.2*x)*bell((y+.047)*3.74);
    let tip=.134*bell((y+.197)*10.13)*bell(x*10.4);
    let nostril=.093*bell((a-.109)*18.)*bell((y+.226)*15.)-.067*bell((a-.089)*28.)*bell((y+.261)*47.);
    let philtrum=.017*bell((a-.047)*41.)*bell((y+.322)*14.);
    let nose=bridge+tip+nostril+philtrum;
    let corners=1.-smoothstep(.086,.299,a);
    let lips=y+.46+.019*jawMove-.33*x*x+.009*cos(x*33.)*corners;
    let gap=.009+.033*jawMove;
    let mouth=bell(lips/gap)*corners;
    let upper=.063*bell((lips-.023-gap*.87)*28.);
    let lower=.076*bell((lips+.031+gap*.91)*21.);
    let lip=(upper+lower)*corners-.113*mouth;
    let chin=.071*bell((y+.787)*8.)*bell(4.1*x);
    let face=vec3f(x,y-.103*jawMove*taper,forehead+mask*(cheek+eye+nose+lip+chin));
    let azimuth=.54-.378*cos(TAU*m.progress)+.041*voice;
    let lean=mix(1.,-1.,smoothstep(.47,.86,m.memory));
    let yz=turn(face.yz,-.084-.13*voice+.052*sin(.27*t));
    let xz=turn(vec2f(x,yz.y),lean*azimuth);
    let head=vec3f(xz.x,yz.x,xz.y);
    let sensor=band(m.deck,slice%16u,.31*level);
    let bite=hammer(stage.music[m.deck].air[(slice/8u)%8u],.09*level);
    let ridge=seed(slice);
    let wear=.11*pow(1.-level,4.)+pow(1.-max(.0,front),3.);
    let strip=pow(ridge,14.);
    let wave=sin(19.*y+.79*t+front*2.14);
    let bend=(strip*(.053+.42*bite)+(.076+.84*(1.-weight))*wave)*wear;
    let shift=vec3f(bend*lean,.022*wear*sin(7.*phi+3.*y),.16*strip*sensor*wear);
    let p=(head+shift)*1.24+vec3f(.23*lean,-.097,.19);
    let gold=vec3f(1.64,.211,.011);
    let frost=vec3f(.71,.89,1.13);
    let lidLight=mask*bell(curve*6.61)*bell(crease*43.);
    let accent=mask*corners*bell(lips*14.);
    let tint=mix(frost,gold,smoothstep(.04,.89,lidLight+.91*accent+.31*strip));
    let shadow=1.-.64*orbit*bell(eyeLine*8.);
    let contour=mask*(1.-.97*mouth)*shadow;
    return Facet(p,tint*contour,vec3f(13.,weight,.38*bite+.46*strip+1.66*lidLight));
}
fn bank(id:u32,u:f32,h:f32,m:Music)->Facet {
    let row=id/4u;
    let j=row/84u;
    let beam=f32(j);
    let cut=row%84u;
    let along=f32(cut)/83.;
    let edge=abs(2.*along-1.);
    let face=(f32(id%4u)+h)*.25;
    let t=m.flow;
    let deck=m.deck;
    let reply=1.-smoothstep(.22,.29,m.phrase.z);
    let recent=rhythm(deck,.29*along);
    let read=array<f32,3>(recent.x,recent.y,recent.w)[j];
    let live=array<f32,3>(m.power.x,m.power.z,m.power.w)[j];
    let pressure=smoothstep(.043,array<f32,3>(.352,.231,.173)[j],live);
    let energy=band(deck,u32(round(4.*along))+4u*j,.51*along);
    let hit=read*.84+.33*energy;
    let crest=seed(cut+117u*j);
    let armed=step(.814,crest);
    let corner=floor(u*4.);
    let a=corner*PI*.5+.37;
    let axis=vec2f(cos(a),sin(a));
    let rim=mix(axis,vec2f(-axis.y,axis.x),fract(4.*u));
    let bevel=1.-pow(abs(2.*face-1.),7.);
    let fracture=(.48*energy+.36*read)*step(.79,crest);
    let width=(.12+.16*pressure+.11*hit+.39*fracture)*(.93-.43*edge);
    let fin=vec2f(width,.15+.17*pressure)*bevel*rim;
    let arm=turn(fin,.37*t+beam+4.21*along+.73*reply);
    let tip=pow(max(.0,edge),3.);
    let d=(along-.5)*3.28+.072*(face-.5);
    let offset=vec2f(d,.82+.16*pressure+.19*energy+.12*hit+.13*tip);
    let fold=.32*sin(8.3*along+.21*t+beam);
    let stripe=.241*sin(21.*along+.63*t)+.49*pressure;
    let delta=(2.*crest-1.)*(.81*fracture+.31*armed*hit);
    let trough=arm.x+delta+.093*fold;
    let yaw=.53*hit-.31*energy;
    let tooth=turn(offset+vec2f(.14*hit,trough),.19*pressure+.17*yaw);
    let phase=TAU*(along+.021*(face-.5))+.191*t;
    let hoop=turn(vec2f(.71+trough+.23*pressure+.19*hit,.0),phase);
    let ring=hoop*vec2f(.69,.97)+vec2f(.09*hit,.72);
    let reprise=mix(tooth,ring,reply);
    let xy=turn(reprise,beam*TAU/3.+.14*sin(.64*t)+.073*t);
    let z=arm.y+.47*fold+.32*stripe-.47-.26*d+.53*read;
    let activate=smoothstep(.118,.65,m.score.z);
    let folded=vec3f((along-.5)*6.4+.014*(face-.5),.71*(beam-1.)+arm.x*.46+.28*read+.21*energy,arm.y);
    let p=mix(folded,vec3f(xy*vec2f(1.17,.839),z),activate);
    let ink=mix(vec3f(.73,1.56,.003),vec3f(.26,1.49,.029),reply);
    let light=clamp(.22*energy+.73*pressure+.51*hit+.26*(1.-activate),.0,1.69);
    let enamel=select(vec3f(.49,.61,1.06),ink,armed>.0);
    let metallic=select(enamel*.13,vec3f(.92,1.21,1.28),cut%7u==0u);
    let coat=mix(metallic,ink,armed);
    return Facet(p,coat,vec3f(14.,light,armed+fracture));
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
    let hit=pulse(m,age);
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
    let room=visage(m);
    let fly=turn(base*vec2f(1.13,1.),-.14*m.turntable);
    let ledge=vec2f(fly.x,fly.y+1.31*s);
    let ceiling=base+mix(vec2f(2.29*s,.0),vec2f(.0,2.46*s),reply);
    let stageWall=vec3f(ceiling,z+bend-2.42);
    let p=mix(mix(stageWall,vec3f(base,z+bend),race),vec3f(ledge,z+bend-3.12),room);
    let accent=mix(vec3f(.74,1.73,.012),vec3f(1.67,.032,.006),race);
    let steel=mix(vec3f(.016,.031,.084),vec3f(.012,.031,.29),race);
    let intensity=.043+.34*peak+.44*rim+.22*hit.z+1.42*edge;
    let thread=step(.93,grain);
    let ice=mix(vec3f(.67,1.,1.3),accent,smoothstep(.75,.84,grain+.39*hit.z));
    let hue=mix(steel,ice,smoothstep(.39,.66,rim+.36*grain));
    let amount=clamp((.31+.71*taper)*(intensity+.59*thread),.01,1.91)*(.073+.927*race);
    return Facet(p,hue*amount*(1.-.41*room),vec3f(.67,amount,grain));
}
fn breaker(b:u32,s:f32,q:f32,u:f32,m:Music,elapsed:f32)->vec4f{
    let k=f32(b);
    let t=m.flow-1.24*elapsed;
    let left=s<0.;
    let flank=select(1.,.0,left);
    let age=.047*k+.24*q+.21*flank+elapsed;
    let bass=band(m.deck,1u,age);
    let chord=band(m.deck,4u,age+.16);
    let growl=band(m.deck,6u,age+.064);
    let voice=band(m.deck,10u,age+.041*u);
    let hiss=band(m.deck,14u,age+.083*u);
    let beat=pulse(m,age);
    let lift=.41*bass+.52*chord+.56*beat.x;
    let crest=.56*growl+.28*voice+.24*hiss;
    let phase=.63*t+k*2.31+flank*3.31;
    let roll=.19*cos(phase+2.2*q)+.17*sin(4.*q+.26*t);
    let shelf=sin(3.73*q-1.52*u+.71*phase);
    let streak=sin(15.*q+3.8*u+1.1*phase);
    let scallop=.43*sin(24.3*q+5.1*u-.74*t)+.28*sin(47.*q+.62*t)+.25*cos(77.*q+t*.34);
    let lip=smoothstep(.53,.96,u);
    let reply=exchange(m);
    let memory=smoothstep(.61,.9,m.memory);
    let main=b==0u;
    let shoulder=select(1.01,.47,left);
    let tide=select(1.23,.86,flank>.5);
    let coil=2.22+u*(1.53+1.68*u+1.38*lift+.75*crest+.44*roll)+.37*shelf+.41*scallop*lip;
    let r=.42+1.66*(1.-u)+(.46*crest+.49*lift)*sin(PI*u)+.23*roll+.11*shelf+.02*streak;
    let tuft=(.09*scallop+.04*sin(65.*q+.54*phase+4.3*u))*lip;
    let x=shoulder+.82+1.36*reply-.78*lift+.31*shelf+roll-r*cos(coil)+.97*(1.-u)*(1.-u);
    let y=-.52-.52*flank+.48*lift+roll-.48*reply-r*sin(coil)-1.23*pow(1.-u,2.31)+.21*streak*u*u+tuft;
    var base=vec2f(s*x,y)*tide;
    let back=vec2f(s*(.23+.87*cos(phase*.36)+x*.67),y*.47-.64+.28*sin(phase))-.081*k;
    base=select(back,base,main);
    let a=.1*s*memory+.08*sin(.23*t);
    let point=turn(base,a);
    let z=1.3-1.24*k-1.65*q+.26*sin(PI*u)+.18*roll+tuft;
    let dye=clamp(.19+.18*shelf+.54*lip+.41*crest+.44*scallop+.13*streak,.0,1.);
    if b%2u==1u {
        let distance=q+max(.0,k-1.)*.51;
        let across=12.*(u-.5);
        let xz=turn(vec2f(across,2.*q),.17*s*cos(.33*phase)+.19*s);
        let chop=sin(1.81*xz.x+1.24*phase+4.*q);
        let broken=sin(2.64*xz.x-1.23*phase+6.*q)+.38*sin(5.8*xz.x+.74*phase);
        let height=.061*chop+.092*s*broken+.23*lift+.06*roll-.23*s+.11*q;
        let apron=select(0.,1.18*pow(1.-q,2.1),b==1u && s>0.);
        let horizon=vec3f(across,-1.19+height-.13*distance-apron,1.18-3.3*distance+.15*broken);
        return vec4f(horizon,.07+.17*broken+.07*streak);
    }
    return vec4f(point,z,dye);
}

fn windblown(id:u32,u:f32,v:f32,m:Music)->Facet{
    let i=id/4u;
    let j=i%8u;
    let h=seed(i+456u);
    let d=seed(i+338u);
    let spark=seed(i+31u);
    let n=select(stage.music[m.deck].body[j],stage.music[m.deck].air[j],h>.55);
    let dt=max(.0,n.x-.086*spark);
    let k=f32(id%4u)+v;
    let s=select(-1.,1.,seed(i+617u)>.67);
    let envelope=smoothstep(.0,.04,dt)*(1.-smoothstep(.27,.86,dt))*smoothstep(.32,.87,n.y);
    let phase=k*PI*.5;
    let root=breaker(0u,s,d,.62+.19*spark,m,dt);
    let lift=.71+1.51*n.y+1.33*d;
    let drift=vec3f(-s*(1.26+.83*d+2.9*h),lift,.4+.96*cos(d*9.));
    let path=drift*dt-vec3f(.0,5.7*dt*dt,.0);
    let radius=.009+.023*spark*spark;
    let span=sin(PI*u)*radius;
    let glob=span*vec2f(cos(phase),sin(phase));
    let tangent=normalize(drift-vec3f(.0,11.4*dt,.0));
    let streak=vec3f(glob,.0)+tangent*(u-.5)*radius*(1.8+6.1*h);
    let color=select(vec3f(.003,.004,.012),vec3f(1.25,1.18,.89),d>.67);
    return Facet(root.xyz+path+streak*envelope,color,vec3f(.024,.65,.09));
}
fn tideSheet(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music)->Facet{
    let channel=(15.*q+.5+.5*v)/16.;
    let p=breaker(b,s,channel,u,m,0.);
    let echo=smoothstep(.61,.88,m.memory);
    let vermilion=mix(vec3f(.11,.002,.001),vec3f(.94,.017,.003),.5+.5*s);
    let indigo=mix(vec3f(.001,.008,.045),vec3f(.003,.036,.14),.5+.5*s);
    let warm=.39*exchange(m);
    let brush=mix(indigo,vermilion,clamp(warm+.68*echo,.0,1.));
    return Facet(p.xyz,brush,vec3f(.89,p.w,channel));
}
fn spoken(m:Music)->f32 {
    if m.words.z==.0 {return .0;}
    return smoothstep(.0,.067,m.words.x)*(1.-smoothstep(.0,.23,m.words.x-m.words.y));
}
fn grin(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet {
    let s=select(1.,-1.,id>=512u);
    let ix=(id/32u)%16u;
    let j=f32(ix)-7.5;
    let ring=id%32u;
    let solid=ring<24u;
    let curve=select((f32(ring)-24.+h)*.125-.5,.0,solid);
    let row=j+curve;
    let z=abs(row)*.125;
    let t=m.flow;
    let echo=echoOf(deck);
    let snarl=smoothstep(.57,.88,m.memory);
    let answer=snarl*sin(PI*m.progress);
    let attack=rhythm(deck,.089*z);
    let body=band(deck,5u,.263*z);
    let voice=band(deck,9u,.16*z);
    let metal=band(deck,13u,.15*z);
    let hit=hammer(stage.music[deck].air[ix%8u],.074*u);
    let syllable=stage.parts[deck].voices.y;
    let vowel=clamp(.53*body+.63*voice+.26*attack.z+.34*syllable+.29*m.tone.w,.0,1.);
    let step=clamp(attack.x-.35*attack.z,.0,1.);
    let open=.06+.27*vowel+.41*attack.y+.47*echo+.28*answer-.34*step;
    let diction=spoken(m)*(.61+.13*m.tone.w);
    let bite=max(.051,max(open,diction)*(1.-.86*z*z));
    let fang=select(.0,1.,abs(j)==select(3.5,2.5,s>0.));
    let incisor=select(.0,1.,abs(j)<1.);
    let canine=fang*(.87+.13*snarl)*select(.69,1.,s>0.);
    let jaw=1.21*z*z-.34+.087*sin(.31*t);
    let phase=TAU*(f32(ring%24u)+h)/24.;
    let raised=1.-smoothstep(.69,.86,u);
    let taper=(.91+.09*sin(PI*u)-.24*u*u)*smoothstep(.0,.058,u+.029)*(1.-smoothstep(.87,1.,u));
    let point=1.-.98*canine*pow(1.-u,1.64);
    let size=select(.913,1.,s>0.)*(1.+.063*incisor);
    let width=.235*taper*point*size;
    let depth=.162*taper*(.76+.19*sin(PI*u));
    let corner=vec2f(cos(phase),sin(phase));
    let shape=sign(corner)*pow(abs(corner),vec2f(.56));
    let x=width*shape.x;
    let y=.72*u-.41*canine*(1.-u)-.024*incisor;
    let dent=.028*cos(3.8*shape.x)*raised;
    let crown=vec3f(x,y,depth*shape.y+dent+.093*sin(PI*u));
    let arch=select(.064*cos(PI*z),.044*sin(5.*PI*z),s>0.);
    let puff=1.-.47*z*z;
    let lip=vec3f(.0,.64+arch+.249*puff*cos(u*TAU),(.32*sin(u*TAU)+.17)*puff);
    let jewel=select(lip,crown,solid);
    let a=row*.161+jewel.x/3.;
    let split=answer*(.22+.54*echo);
    let arc=turn(vec2f(2.98+jewel.z+.27*split,0.),a);
    let chin=jaw+s*(bite+jewel.y*(1.-.19*z));
    let p=vec3f(arc.y,chin,arc.x-2.71+.19*s);
    let bend=turn(p.xy,.093*m.bow.x+.047*sin(.26*t)+s*split*.63);
    let q=vec3f(bend-vec2f(0.,.23),p.z-1.27*echo-.69);
    let ink=vec3f(.002,.001,.006);
    let scarlet=vec3f(.641,.001,.008);
    let pearl=vec3f(.82,.78,.69);
    let gold=vec3f(1.59,.54,.047);
    let hot=smoothstep(.64,.99,attack.w+.63*metal)*raised;
    let stripe=pow(max(.0,.5+.5*cos(3.14159*j+7.*m.progress)),4.);
    let enamel=mix(pearl,gold,canine);
    let shine=select(scarlet,mix(enamel,ink,.79*stripe*snarl),solid);
    let dye=mix(shine,scarlet,smoothstep(.49,.94,u)*.18);
    return Facet(q,dye,vec3f(3.25,.12*hot+.43*hit+.16*attack.w,select(2.+row*.059,shape.x,solid)));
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
    let e=pulse(m,.2+q*.42);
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

fn column(z:f32,m:Music)->vec3f {
    let t=m.flow;
    let turnIn=smoothstep(.67,.89,m.memory)*(1.-smoothstep(.67,1.77,m.activity.z));
    let flood=smoothstep(.64,1.41,m.activity.z);
    let crown=smoothstep(1.61,2.73,m.activity.z);
    let wind=sin(5.83*z+.31*t);
    let arc=.78*cos(7.9*z-.23*t)+.23*wind;
    let wave=vec3f(9.27*(z-.5),arc-.28+.46*z,.73*wind-.64);
    let bore=vec3f(.87*sin(4.97*z+.15*t),.54*cos(6.2*z-.24*t),3.37-10.1*z);
    let coil=turn(vec2f(1.93+1.11*sin(2.54*z+.16*t),0.),5.93*z+.22*t);
    let knot=vec3f(coil*vec2f(1.08,.66),.83*cos(11.1*z+.28*t)-.85);
    let mantle=vec3f((z-.5)*6.87,.11*wind-.23,1.11*cos(6.28*z+.27*t)-1.07);
    return mix(mix(wave,bore,turnIn),mix(knot,mantle,crown),flood);
}
fn mercury(b:u32,s:f32,q:f32,u:f32,v:f32,m:Music,deck:u32)->Facet{
    let rib=b*16u+u32(round(15.*q));
    let z=(f32(rib)+.5)/128.;
    let t=m.flow;
    let fleet=smoothstep(.67,.89,m.memory);
    let flood=smoothstep(.64,1.41,m.activity.z);
    let crown=smoothstep(1.61,2.73,m.activity.z);
    let bore=fleet*(1.-flood);
    let origin=column(z,m);
    let tangent=normalize(column(z+.004,m)-column(z-.004,m));
    let up=normalize(cross(tangent,vec3f(.081,.99,.045)));
    let side=cross(up,tangent);
    let pressure=band(deck,1u,.93*z);
    let mid=band(deck,6u,.78*z);
    let rasp=band(deck,10u,.61*z);
    let spark=band(deck,14u,.25*z);
    let attack=pulse(m,z*.435);
    let guard=select(.0,1.,rib%8u==0u);
    let rod=select(.0,1.,rib%8u==1u);
    let shell=sin(PI*pow(u,.84));
    let phase=.54*cos(8.36*z+1.03*s+.23*t)+.38*mid;
    let plate=f32(rib%8u);
    let gate=smoothstep(.14,.62,rasp);
    let arcWidth=2.52-.61*gate+.27*bore+.18*sin(42.*z+.18*t);
    let angle=(u-.5)*s*arcWidth+phase+PI*.5*s+.74*z;
    let bend=.22*cos(7.*u+7.2*z+.24*t)+.16*s*sin(13.*u+8.5*z);
    let envelope=.29+.71*pow(max(.0,sin(PI*z)),.57);
    let radius=(.52+.57*pressure+.26*mid+.13*attack.x+.21*guard)*envelope;
    let jaw=mix(radius,.98+.71*z+.42*pressure,bore)+.103*shell+.18*bend;
    let tip=pow(abs(2.*u-1.),3.);
    let horn=tip*(.067+.19*guard+.21*spark);
    let vent=step(4.5,plate);
    let wave=1.+.051*sin(11.*z+14.*u)+.012*sin(31.*u+.27*t);
    let faceWidth=(.034+.13*guard+.014*mid)*(.92-.73*tip);
    let corner=PI*(v+.25);
    let d=(jaw+horn+(.051+.071*guard)*cos(corner))*wave*(1.-.47*rod-.14*vent);
    let a=turn(vec2f(d,.029*bend),angle);
    let width=faceWidth*sin(corner)*(.64+.76*shell);
    let tail=width+.26*sin(PI*u+PI*z)+.19*rasp*cos(u*TAU)-tip*(.42+.57*guard+.4*mid);
    let p=origin+up*a.x+side*a.y+tangent*tail;
    let shoulder=sin(z*PI);
    let az=TAU*z+.19*t+s*(.12+1.27*u)+.43*mid;
    let fin=turn(vec2f(.73+.45*pressure+u*(2.88+shoulder+guard*.43),width*1.68),az);
    let wing=vec3f(fin*vec2f(1.45,.77),1.03*cos(2.*az)+.66*sin(9.*u+4.*z)+.083*v+.63*gate);
    let pinch=smoothstep(.6,.96,abs(2.*u-1.));
    let chroma=mix(vec3f(.41,1.52,.003),vec3f(1.56,.008,.022),flood);
    let emitter=clamp(rod*(.31+1.17*rasp+.48*pressure)+.41*guard*pinch+.47*attack.z+.09*attack.y,.0,2.1);
    let ember=mix(chroma,vec3f(1.3,.35,.01),crown*(.38+.42*q));
    return Facet(mix(p,wing,crown*.88),ember,vec3f(1.94,emitter,.11+.52*mid+.92*guard));
}
fn ocean(m:Music)->f32 {
    if m.written>.5 && m.form==SEA {
        let act=stage.shot[m.deck].act;
        return .43*act.y+.93*act.z+act.w;
    }
    return (1.-garden(m))*smoothstep(.63,.92,lyric(m))*smoothstep(.185,.56,m.phrase.y);
}
fn constellation(m:Music)->f32 {
    let arrive=1.-smoothstep(.31,.94,ocean(m));
    let scatter=smoothstep(.57,.89,m.phrase.y)*smoothstep(2.65,4.07,m.activity.z);
    let fall=stage.shot[m.deck].act;
    return mix(min(1.,.96*arrive+.87*scatter),fall.z+.86*fall.y,m.written);
}
fn fluke(u:f32,t:f32)->f32{
    return sin(1.4*t-u*3.)*.77*pow(1.-u,3.)+.19*sin(PI*u);
}
fn leviathan(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet{
    let child=id>=320u;
    let row=id%320u;
    let tide=ocean(m);
    let distance=smoothstep(.46,.84,m.phrase.y);
    let t=.093*m.flow+.37*m.bow.w+select(0.,2.5,child);
    let swell=history(deck,select(.13,.77,child));
    let stroke=sin(t*1.4);
    let blue=vec3f(.0011,.014,.043);
    let pearl=vec3f(.37,.49,.68);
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
        let throat=sin(a*46.+1.1*sin(PI*u))*belly*smoothstep(.27,.74,u);
        let chin=1.-smoothstep(.0,.068,abs(y+.29-.48*smoothstep(.78,1.,u)));
        let lip=chin*smoothstep(.73,.77,u);
        let height=(.069+.54*back+.008*throat-.036*lip)*cap;
        let thickness=(.095+.52*back-.021*lip)*cap;
        p=vec3f((u-.5)*4.78,fluke(u,t)+height*y,thickness*z);
        let vein=pulse(m,.71*(1.-u));
        let voice=band(deck,6u+u32(7.*u),.78*(1.-u));
        let wave=cos(57.*u+1.1*sin(7.*a)+3.*sin(7.*u+2.*t));
        let stripe=.12+.28*pow(abs(wave),4.);
        let key=smoothstep(.59,.89,.71*y+.21*z+.148*wave);
        dye=mix(blue,pearl,key*.38+belly*(.34+.16*throat))*(1.-lip*.96);
        dye+=vec3f(.003,.073,.087)*stripe*(.27+vein.y);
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
    let ridge=history(deck,.15+.51*clamp(.5-p.x/4.78,.0,1.));
    p.y+=.14*(ridge.y-swell.y);
    p.z+=.13*(ridge.x-swell.x);
    let roll=turn(p.yz,.29*sin(.54*t)+.3+.16*swell.x);
    let xy=turn(vec2f(p.x,roll.x),.1+.26*sin(.72*t+.1));
    let yaw=turn(vec2f(xy.x,roll.y),.56*sin(.43*t)+.14);
    let size=select(.754+.43*distance,.34,child);
    let place=select(vec3f(1.41*sin(.29*t),.61+.19*sin(.73*t),-.76-.56*cos(t*.41)),
                     vec3f(-1.14+1.21*sin(.4*t),-.057+.24*cos(.56*t),-1.17),child);
    let second=smoothstep(.43,.9,m.lens.y);
    let arrive=select(tide,smoothstep(.37,.83,tide)*second,child);
    let travel=vec3f(-4.*(1.-arrive),.38*(1.-arrive),-6.5*(1.-arrive));
    let altitude=vec3f(.168*swell.x,.23*swell.y,.36*swell.z);
    let body=place+altitude+travel+size*vec3f(yaw.x,xy.y,yaw.y);
    return Facet(body,max(vec3f(.0),dye)*arrive,vec3f(4.+constellation(m),gleam*arrive,star*arrive));
}
fn carp(id:u32,u:f32,h:f32,m:Music,deck:u32)->Facet {
    let mirror=id>=320u;
    let row=id%320u;
    let side=select(1.,-1.,mirror);
    let t=m.flow+.63*side;
    let cry=hymn(deck,select(.07,.24,mirror));
    let lead=band(deck,select(7u,11u,mirror),.24*(1.-u));
    let surge=band(deck,select(4u,8u,mirror),.17*u);
    let gold=vec3f(1.34,.47,.043);
    let pearl=vec3f(.61,.91,1.09);
    let scale=select(vec3f(1.63,.008,.004),pearl,mirror);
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
        let angle=-.67+.44*sin(1.93*t+.39*s)+.47*lead;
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
        .41+.56*side*cos(.17*t)+.51*m.arc.y+.21*cry);
    let roll=turn(vec2f(side*xy.x,xy.y),duetBeat*side*(.73+.21*sin(1.67*t)));
    let shape=vec3f(roll,yaw.y);
    let burst=m.score.z;
    let recall=max(smoothstep(.69,.9,m.memory)*burst,duetBeat);
    let presence=duet(m)*(1.-burst+recall);
    let size=select(.94,.79,mirror)*(.87+.27*m.arc.x+.19*recall);
    let angle=.56*m.flow+side*PI*.5+.84*p.x;
    let radius=.88+bank.x*.76+.086*lead;
    let course=turn(vec2f(radius,0.),angle);
    let circle=vec3f(.34+course.x,.08+course.y,.38*sin(angle+.53*m.flow)+.73*bank.y+.24);
    let position=mix(anchor+shape*size,circle,recall)+vec3f(.0,0.,-7.8*(1.-presence));
    dye=mix(dye,mix(coal,scale,grain),duetBeat*.42);
    return Facet(position,dye*presence,vec3f(6.,flare*presence,grain*presence));
}

fn unspoken(m:Music)->f32 {
    if m.written>.5 && m.form==THREAD {
        return stage.shot[m.deck].act.x*smoothstep(.31,.87,m.lead.y);
    }
    let hush=1.-smoothstep(.48,1.18,m.activity.y);
    return hush*smoothstep(.137,.218,m.arc.y+.47*m.arc.z)*cut(m)*(1.-street(m))*m.score.y;
}
fn stitch(j:u32,u:f32,m:Music)->vec3f {
    let t=m.flow;
    let s=select(-1.,1.,j%2u==0u);
    let k=f32(j/2u);
    let a=u*2.-1.;
    let bend=sin(PI*u);
    let pluck=band(m.deck,9u,.13*u);
    let breath=band(m.deck,6u,.23*(1.-u));
    let air=band(m.deck,14u,.26*u);
    let width=.76+.43*breath+.31*echoOf(m.deck)+.26*m.tone.w;
    let shape=TAU*u+.64*t+.83*k;
    let theta=TAU*u*2.+.57*sin(t*.63)+.083*k;
    let x=width*a+.64*sin(theta)*bend*(.43+pluck);
    let y=s*(.44*a+.11*k+.69*sin(shape)*bend+.26*pluck*cos(theta*1.47));
    let z=.34+.51*cos(shape)*bend+.35*air+.16*s;
    let pull=history(m.deck,.47*abs(a));
    let curl=vec2f(.42*pull.x,.47*pull.y)*bend;
    let letter=vec3f(turn(vec2f(x,y)+curl,.34*m.bow.x-.19*m.bow.y),z);
    let face=unspoken(m);
    let accent=band(m.deck,8u,.041*abs(a));
    let talk=smoothstep(.23,.53,accent)*smoothstep(.61,.99,stage.parts[m.deck].drums.w);
    let part=spoken(m);
    let lip=select(.032+.33*talk,.03+.24*breath,s>0.)+.45*part;
    let cupid=select(.0,.12*sin(PI*a*2.)*a,s>0.);
    let arch=.91*a*a-.33+.061*part;
    let mouth=vec3f(2.47*a,arch+s*bend*(lip+.091*k+.084*pluck)+cupid,.56-.81*a*a-.29*k);
    return mix(letter,mouth,face);
}
fn cord(id:u32,u:f32,h:f32,m:Music)->Facet {
    let j=id/32u;
    let s=select(-1.,1.,j%2u==0u);
    let k=f32(j/2u);
    let angle=(f32(id%32u)+h)*TAU/32.;
    let n=stage.music[m.deck].melody[j];
    let strike=hammer(n,.18*u);
    let pulse=hammer(stage.music[m.deck].air[j],.13*u);
    let start=stitch(j,u,m);
    let tangent=normalize(stitch(j,u+.003,m)-stitch(j,u-.003,m));
    let up=normalize(cross(tangent,vec3f(.013,.041,1.)));
    let side=cross(tangent,up);
    let thorns=pow(max(0.,cos(PI*12.*u)),11.);
    let pearl=pow(max(0.,cos(PI*8.*u)),31.);
    let bevel=.021+.012*cos(7.*angle+78.*u);
    let span=.63+.47*sin(PI*u);
    let width=select(.051+.044*strike,.014+.007*pulse,j>=2u);
    let radius=width*span+pearl*bevel+thorns*(.04+.23*pulse)*max(.0,cos(angle*3.+.4*k));
    let p=start+radius*(up*cos(angle)+side*sin(angle));
    let red=vec3f(1.58,.0011,.0064);
    let silver=vec3f(.31,.59,.86);
    let hue=select(red,silver,j>=2u);
    let tint=mix(hue,vec3f(.89,.74,.57),.84*pearl)*(1.-.92*unspoken(m)*step(1.,k));
    let light=.21+.54*strike+.91*pulse*thorns;
    return Facet(p,tint,vec3f(3.,light*select(.21,.61,s<0.),.63+.32*thorns));
}
fn conductor(m:Music)->f32 {
    let hands=1.-stage.shot[m.deck].act.x;
    let direct=hands*(1.-street(m))*(1.-fault(m))*(1.-duet(m))*(1.-lyric(m))*(1.-wings(m))*(1.-fast(m))*(1.-silver(m))*(1.-groove(m));
    let echo=echoOf(m.deck);
    return clamp(direct*m.score.y+cut(m)*(1.-street(m))*echo*m.score.z,0.,1.);
}
fn gesture(b:u32,deck:u32)->vec4f{
    var reach=0.;
    var press=0.;
    var pluck=0.;
    var air=0.;
    for(var i=0u;i<8u;i++){
        let n=stage.music[deck].melody[i];
        let key=smoothstep(.1,.48,1.-abs(4.*n.z-f32(b)));
        let attack=n.y*smoothstep(0.,.174,n.x)*exp(-1.73*max(0.,n.x-.43-n.w));
        reach=max(reach,attack);
        pluck=max(pluck,key*hammer(n,0.));
        press=max(press,hammer(stage.music[deck].body[i],.022*f32(b)));
        air=max(air,hammer(stage.music[deck].air[i],.024*f32(b)));
    }
    return min(vec4f(1.),vec4f(reach,press,pluck,air));
}
fn finger(d:u32,u:f32,angle:f32,g:vec4f,t:f32)->vec4f{
    let k=f32(d);
    let bend=.27*g.y+.84*g.z+.11*g.w;
    let spread=.27+.05*sin(1.44*t+k*1.6);
    let start=vec3f(.915+.056*sin(1.7*k),-.285+k*.19,.02);
    let len=array<f32,5>(.93,1.,.91,.745,.79)[d];
    var p=start;
    var flex=1.18-.82*g.x+.17*sin(t+.7*k);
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
        let along=4.19*u-3.135;
        let taper=.232+.071*max(.0,-along);
        let palm=smoothstep(-.12,.44,along);
        let fingerPad=.031*cos(4.*PI*sin(theta)+.11);
        let cap=1.-smoothstep(.814+fingerPad,1.014+fingerPad,along);
        let ridges=.019*cos(12.*theta)*palm*cap;
        let width=mix(taper,.411,palm)*cap+ridges;
        let trim=smoothstep(.31,.67,along)*cap;
        let cords=pow(.5+.5*cos(4.*PI*sin(theta)+.13),3.);
        let height=mix(.204,.154,palm)*cap+.028*cords*trim;
        let rib=.044*sin(PI*clamp(along,0.,1.));
        let fold=pow(max(0.,sin(along*43.)),6.);
        let cuff=smoothstep(.09,.11,-along)*(1.-smoothstep(.24,.25,-along));
        p=vec3f(along,width*sin(theta),height*cos(theta)+rib);
        p.z+=.063*fold*(1.-palm)*cos(theta)+.041*cords*trim;
        gild=.37*(1.-palm)*fold+.59*cuff+.71*cords*trim;
        shine=gild*(.073+.29*g.w+.11*g.z);
        edge=.27+.73*cap;
    }
    let roll=.47+.58*sin(t*.27+2.*s);
    let tilt=turn(p.yz,roll);
    let orient=turn(vec2f(p.x,tilt.y),.19*sin(t*.43+s)+.27);
    let yaw=turn(vec2f(orient.x,tilt.x),.28+.13*sin(.53*t));
    let posture=vec3f(s*yaw.x,yaw.y*s,orient.y);
    let amount=conductor(m)*(1.-unspoken(m));
    let reach=amount*(.025+.975*smoothstep(.08,.61,g.x));
    let origin=vec3f(-(5.86-2.63*reach)*s,-.27*s+.21*sin(t*.54+s),.36+.18*s);
    let at=origin+posture*(1.23+.094*g.x);
    let accent=select(vec3f(.35,.75,1.5),vec3f(1.55,.038,.002),s>0.);
    let dye=mix(vec3f(.013,.017,.028),accent,gild);
    return Facet(at,dye,vec3f(3.,shine,.46+.49*edge));
}

fn body(b:u32,row:u32,u:f32,v:f32,m:Music)->Facet{
    let k=f32(b);
    let a=(f32(row)+v)*TAU/16.;
    let side=select(1.,-1.,row<8u);
    let stream=1.-smoothstep(.0,.42,u);
    let wake=sin(2.21*m.flow+.62*k+u*6.);
    let chest=sin(PI*clamp((u-.33)/.51,.0,1.));
    let neck=exp(-pow(abs(u-.813)*23.,2.));
    let beak=select(.0,.029*(1.-smoothstep(.86,1.,u)),u>.82);
    let radius=.161*pow(max(.0,chest),.82)+.124*neck+beak+.071*pow(max(0.,sin(PI*stream)),.78);
    let x=-1.36+u*2.31;
    let y=radius*sin(a)+.28*stream*side+.12*smoothstep(.63,.827,u);
    let z=radius*cos(a)+.15*stream*wake;
    let p=flightPoint(b,vec3f(x,y,z),m);
    let navy=vec3f(.002,.008,.022);
    let gold=vec3f(1.39,.62,.087);
    let throat=vec3f(.87,.051,.009);
    let bib=smoothstep(-.14,.12,-sin(a))*smoothstep(.62,.84,u);
    let band=smoothstep(.34,.61,u)*smoothstep(.3,.86,cos(a));
    let feather=mix(navy,vec3f(.017,.146,.34),.68*band);
    let base=mix(feather,throat,bib);
    let eye=length(vec2f((u-.826)*14.,abs(sin(a)-.27)*.68));
    let pupil=mix(gold,navy,1.-smoothstep(.17,.23,eye));
    let head=mix(base,pupil,1.-smoothstep(.28,.33,eye));
    let ink=mix(head,gold,smoothstep(.865,.901,u));
    return Facet(p,ink,vec3f(.43,.11,.42));
}

fn stamp(id:u32,u:f32,h:f32,m:Music)->Facet {
    let b=id/16u;
    let stroke=id%16u;
    let alt=stroke>=8u;
    let blade=select(-1.,1.,alt);
    let s=select(1.,-1.,b%2u==0u);
    let t=stage.music[m.deck];
    let note=select(t.body[b],t.air[b],alt);
    let age=note.x;
    let reply=m.score.z;
    let heat=hammer(note,.039*u);
    let fade=smoothstep(.24,.83,note.y)*(1.-smoothstep(.13,.63,age));
    let show=smoothstep(.026,.37,age+.18)*fade;
    let cluster=(1.-smoothstep(.13,.66,gesture(0u,m.deck).x));
    let strike=1.-exp(-33.*age);
    let raised=smoothstep(.038,.076,m.power.w);
    let open=mix(.48+.52*cluster,.97*raised,reply)*(1.-unspoken(m));
    let size=(.72+.46*heat)*open;
    let v=(f32(stroke%8u)+h)*.25-1.;
    let direction=select(-1.,1.,id%8u>=2u);
    let taper=1.-pow(abs(2.*u-1.),1.48);
    let brush=(.12+.14*taper+.027*sin(9.*u+.94*f32(b)))*v;
    let nick=.19*pow(abs(v),4.)-.13*sin(11.*v);
    let along=(2.*u-1.)*(strike+.14)-nick*step(.87,abs(v));
    let x=along*blade*.63+.18*brush;
    let y=along*.65+brush-.19*sin(PI*u)*s;
    let vertex=turn(vec2f(x,y),.19*s-.12*blade+.14*heat*s);
    let pos=vec3f(vertex,.14*blade+.18*sin(PI*u)-.067*abs(v));
    let center=vec3f(s*(1.44+.36*strike+.13*reply),.08+.13*s,.26-age*.99);
    let above=vec3f(1.23*s,1.101,-.56);
    let p=mix(center,above,reply)+size*pos*(1.-.36*reply);
    let gouge=pow(abs(v),7.);
    let ink=select(vec3f(1.57,.005,.012),vec3f(.89,.97,1.22),alt);
    let power=show*open*(1.-.85*echoOf(m.deck)*reply)*mix(.38+.62*cluster,1.,reply);
    let paint=mix(ink*.42,ink,step(.28,taper+.12*direction));
    return Facet(p,paint*power,vec3f(.19,.53+heat+.17*gouge,power));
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

// One piece of cloth per side. Every strip shares its two seams with its
// neighbours. As the rail opens, folds gather around the tie-back.
fn curtain(id:u32,u:f32,h:f32,m:Music)->Facet {
    let s=select(-1.,1.,id>=512u);
    let r=(f32(id%512u)+h)/512.;
    let t=m.flow*.18;
    let night=ocean(m);
    let vocal=history(m.deck,.83*(1.-u)+.09*r);
    let pull=mix(.32+.24*m.arc.x,.069+.82*m.lens.y,m.written);
    let lift=night*night;
    let drape=sin(u*2.49+.42);
    let gather=.43*(1.-cos(3.8*u))+.114*u;
    let fall=pull*(.85+.27*gather+.063*vocal.y);
    let phase=TAU*(11.3*r+.31*u+.063*sin(13.*r+u*2.7+t)+.048*s*vocal.x);
    let folds=cos(phase)+.29*sin(2.*phase+.49*u)+.21*cos(phase*.33+u*.94);
    let z=1.16-.45*r+.117*folds+.13*drape;
    let sweep=.047+.047*sin(t*.28+s)+1.78*fall+.16*drape+.48*night;
    let push=.21*(1.-u)*sin(PI*r*3.4)*fall;
    let x=s*(sweep+3.78*r+.019*sin(phase)+2.51*lift+push);
    let hem=-.234*(4.35-z)/1.135+.022+.0085*folds+.087*fall;
    let y=hem+u*3.27+1.8*lift;
    let fringe=exp(-abs(u-.015625)*261.)+.39*exp(-abs(u-.03125)*308.);
    let braid=exp(-abs(r-.009)*387.)+.51*exp(-abs(r-.023)*618.);
    let pool=clamp(.28+.39*folds+.13*sin(52.*r),.0,1.);
    let velvet=mix(vec3f(.004,.002,.012),vec3f(.16,.021,.048),pool);
    let gleam=(fringe+braid)*(.33+.31*pool+.31*m.tone.w);
    return Facet(vec3f(x,y,z),velvet,vec3f(15.,gleam,pool));
}
fn sailScale(m:Music)->f32 {
    if m.written>.5 && m.form==SEA {
        return .63-.16*m.lens.y-.12*ocean(m);
    }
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
    let wind=.62*band(deck,8u,.08+.18*u)+.49*band(deck,12u,.04+.11*h)
        +.39*stage.parts[deck].voices.y*m.lead.y+.31*m.tone.w;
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
        let belly=(1.-u)*sin(PI*h)*(.079+.39*wind+.034*sin(phase+4.1*u));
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
    let xy=turn(p.xy,.048*sin(t*.41)-.025+.078*m.bow.x);
    let roll=turn(vec2f(xy.x,p.z),.42*sin(t*.11)+.19*m.bow.y);
    let depth=1.29+roll.y*size;
    let yaw=turn(vec2f(.46*sin(.11*t-1.),depth),m.yaw+stage.view.z);
    let water=-.234*(4.35-yaw.y)/1.135+.079*size+.011*sin(.29*t);
    let floatAt=vec2f(.46*sin(.11*t-1.),water);
    return Facet(vec3f(floatAt+size*vec2f(roll.x,xy.y),depth),c,vec3f(.32,glint,.17));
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
    let size=mix(.08,.241,w)*life*note.y;
    let angle=1.08*sin(age*10.+k+q*.61);
    let sway=turn(vec2f(.75*s*q+u*.49*s+v*.165,.27*sin(PI*u)),angle);
    let point=vec3f(.14*q-u*(.75-.26*q),sway.x,sway.y);
    let c=turn(point.xy,.34+2.*note.z-.24*age);
    let pos=kitePath(note,b,m,age)+size*vec3f(c,point.z);
    let ink=mix(vec3f(1.42,.27,.013),vec3f(1.37,1.27,.76),q);
    return Facet(pos,ink*life,vec3f(.27,1.24-1.08*smoothstep(.06,.47,age),.42));
}

fn overpass(id:u32,u:f32,h:f32,m:Music)->Facet {
    let t=m.flow;
    let beat=stage.decks[m.deck].clock.y;
    let blue=vec3f(.017,.41,1.48);
    let pink=vec3f(1.68,.018,.081);
    let teal=vec3f(.014,1.19,.96);
    let sky=mix(blue,teal,smoothstep(.43,.77,m.memory));
    let row=f32(id)+h;
    let drums=rhythm(m.deck,.0);
    if id<64u {
        let x=5.74*(row/64.-.5);
        let z=2.28-12.26*u-51.18*pow(u,7.);
        let p=vec3f(x,-1.284,z);
        let stride=min(1.,.08+.92*smoothstep(.62,2.7,m.activity.x)+.31*m.score.y);
        let l=stepFoot(beat,-1.,stride);
        let r=stepFoot(beat,1.,stride);
        let d=min(length(p-l),length(p-r));
        let shadow=exp(-dot(p.xz,p.xz)*1.31);
        let bank=.17+.58*band(m.deck,1u,.31*u);
        let side=mix(sky,pink,.5+.5*sin(1.27*x));
        let lamp=exp(-abs(abs(x)-2.47)*18.);
        let seam=abs(x)>2.81;
        let light=(.13+bank)*lamp+.83*drums.w*exp(-abs(x)*1.71);
        let floor=mix(vec3f(.004,.011,.022),side,.16+.61*light);
        return Facet(p,select(floor,pink,seam),vec3f(10.,light,shadow+.96*exp(-3.7*d)));
    }
    let j=(id-64u)/16u;
    let side=select(-1.,1.,j%2u==1u);
    let phi=TAU*(f32(id%16u)+h)/16.;
    let q=fract((f32(j/2u)+.21-.32*t)/6.);
    let z=1.84-q*19.;
    let light=smoothstep(.0,.17,q)*(1.-smoothstep(.83,1.,q));
    let tone=keyLight(m.deck,j);
    let arc=smoothstep(.81,.94,u);
    let width=.033+.12*smoothstep(.931,.95,u)+.036*exp(-u*11.);
    let height=-1.284+min(.89,u)*3.99;
    let x=side*(2.79-.51*arc-.21*u);
    let lamp=vec3f(x+width*cos(phi),height+.47*min(.89,u)+.061*smoothstep(.91,.98,u),z+.12*arc+width*sin(phi));
    let hot=step(.94,u);
    let lightColor=mix(vec3f(1.07,.71,.26),select(sky,pink,side>0.),.41+.38*drums.w);
    let paint=mix(vec3f(.042,.061,.096),lightColor,hot);
    let flash=light*(.31+hot*(1.29+.66*tone+1.27*drums.y));
    return Facet(lamp,paint,vec3f(9.5,flash,hot));
}
fn stepFoot(beat:f32,s:f32,stride:f32)->vec3f {
    let beatSide=(beat+select(1.,.0,s<.0))*.5;
    let phase=fract(beatSide);
    let j=u32(floor(4.*fract(beatSide*.25)));
    let walk=smoothstep(.53,.97,phase);
    let moves=array<vec2f,4>(vec2f(.49,.19),vec2f(.144,-.16),vec2f(.36,.32),vec2f(.53,-.13));
    let foot=mix(moves[j],moves[(j+1u)%4u],walk);
    let swing=sin(PI*walk);
    let lift=select(.22,.42,j==1u)*swing*stride;
    let kick=select(-.11,.33,j==1u)*swing;
    let step=mix(vec2f(.39,.0),foot+vec2f(kick*.37,kick),stride);
    return vec3f(s*step.x,-1.081+lift,step.y);
}
fn dancer(id:u32,u:f32,h:f32,m:Music,beat:f32)->Facet {
    let bit=id/32u;
    let theta=(f32(id%32u)+h)*TAU/32.;
    let s=select(-1.,1.,bit%2u==1u);
    let t=m.flow;
    let count=PI*beat;
    let swing=sin(count);
    let groove=m.score.z;
    let drum=rhythm(m.deck,.033);
    let stride=min(1.,.08+.92*smoothstep(.62,2.7,m.activity.x)+.31*m.score.y);
    let stepIn=cos(count*2.-.48);
    let pump=drum.x;
    let bump=drum.y;
    let light=drum.w;
    let lift=.041*stepIn-.073*pump-.097*smoothstep(.12,.72,groove)*max(.0,cos(.5*count));
    let weight=.168*stride*swing;
    let center=vec3f(-weight,-.076+lift*stride,.093*cos(.5*count));
    let foot=stepFoot(beat,s,stride);
    let waist=vec3f(s*.156,.0,-.096*swing*s);
    let hip=center+waist;
    let pace=.57*sin(.5*count);
    let chest=center+vec3f(.137*cos(count+.7),.651+.036*stepIn,.083+.136*pump);
    let turn=.34*stride*swing+.36*sin(.233*t)+.27*groove*sin(.5*count)+.14*bump;
    let axis=vec3f(cos(turn),.0,-sin(turn));
    let front=vec3f(sin(turn),.0,cos(turn));
    let shoulder=chest+s*.319*axis+vec3f(0.,.083*s*swing,.0);
    let elbowLift=.5+.5*cos(count+.71*s);
    let reach=smoothstep(.12,.77,.69*groove+.3*stride+.25*bump);
    let raiseArm=pow(max(.0,sin(count*.25+s*1.94)),1.7)*groove;
    let shrug=.26*s+.21*swing+.47*sin(.5*count+s*.41)+.37*(1.-groove);
    let elbow=shoulder+normalize(axis*s*(.24+.33*elbowLift)+front*(.084-.5*s*pace)+
        vec3f(.0,-.83+.64*reach*elbowLift+.19*bump+.85*raiseArm,.0))*.464;
    let curl=.22+.6*sin(.5*count+.41*s)+.19*drum.z-.73*raiseArm;
    let toss=.23*stepIn+.51*s*cos(count-.71)+.33*light;
    let wrist=elbow+normalize(-axis*s*curl+front*(.61-.27*curl)+
        vec3f(.0,shrug*.34-.61+reach*(.57+1.18*toss)+1.26*raiseArm,.0))*.433;
    let tips=wrist+normalize(wrist-elbow)*.123+vec3f(0.,-.048,.031);
    let head=chest+vec3f(.067*swing,.354-.061*pump,.074+.065*bump);
    let shin=foot-hip;
    let along=normalize(shin);
    let dir=normalize(vec3f(.62*s,.0,1.)+.24*front);
    let bend=normalize(dir-dot(dir,along)*along);
    let knee=hip+.51*shin+sqrt(max(.009,.611*.611-.25*dot(shin,shin)))*bend;
    let leg=knee-hip;
    let toe=normalize(vec3f(.33*s-.16*swing*smoothstep(-1.08,-.8,foot.y),-.08,1.));
    let sneaker=foot+vec3f(0.,-.079,.0);
    let red=vec3f(1.13,.002,.012);
    let sky=vec3f(.017,.58,1.42);
    let ivory=vec3f(.82,.81,.76);
    let dark=vec3f(.007,.009,.029);
    let rim=mix(red,sky,smoothstep(.64,.824,m.memory)*groove);
    let cap=sqrt(max(.0,1.-pow(max(.0,abs(2.*u-1.)-.58)/.42,2.)));
    let sleeve=.153-.037*u+.008*cos(u*19.)+.006*sin(31.*u+.63*theta);
    let cuff=smoothstep(.8,.84,u)*(1.-smoothstep(.89,.91,u));
    var ink=dark;
    var p0=vec3f(.0);
    var p1=vec3f(.0);
    var across=axis;
    var width=vec2f(.1);
    var gleam=.0;
    if bit==0u {
        p0=center-vec3f(0.,.14,0.);
        p1=chest+vec3f(.0,.097,.0);
        let puff=.008*cos(35.*u)+.009*cos(theta*6.+4.*u);
        width=vec2f(.302+.069*u,.218+.023*u)+puff;
        let zip=1.-smoothstep(.03,.061,abs(cos(theta)));
        let band=smoothstep(.65,.66,u)*(1.-smoothstep(.69,.71,u));
        ink=mix(dark,rim,smoothstep(.46,.48,u));
        ink=mix(ink,ivory,.76*band);
        gleam=.6*zip*max(.0,sin(theta))+.19*light*band;
    }else if bit==1u {
        p0=chest-vec3f(.0,.023,.0);
        p1=chest+vec3f(.0,.221,-.031);
        width=vec2f(.257,.27);
        ink=rim*.61;
    }else if bit==2u {
        p0=head-vec3f(.0,.21,0.);
        p1=head+vec3f(.0,.241,.0);
        let d=sqrt(max(.0,sin(PI*u)));
        width=vec2f(.224,.241)*d;
        let visor=smoothstep(.27,.31,u)*(1.-smoothstep(.71,.74,u))*smoothstep(-.21,.21,sin(theta));
        let line=exp(-134.*abs(u-.492-.063*cos(theta*2.)));
        let meter=u32(abs(cos(theta))*15.);
        let sound=band(m.deck,meter,.052);
        let slit=step(.42,u)*step(u,.456)*smoothstep(.17,.78,sound);
        let mask=(1.26*line+.77*slit)*visor;
        ink=mix(vec3f(.028,.029,.053),dark*.36,visor)+sky*mask;
        gleam=mask*(.51+drum.z);
    }else if bit==3u {
        p0=center-vec3f(0.,.187,0.);
        p1=center+vec3f(0.,.146,0.);
        width=vec2f(.284,.198);
    }else if bit<6u {
        p0=shoulder+normalize(shoulder-elbow)*.124;
        p1=elbow+normalize(elbow-shoulder)*.097;
        width=vec2f(sleeve)*1.06;
        ink=mix(rim,ivory,step(.62,u)*step(u,.71));
    }else if bit<8u {
        p0=elbow+normalize(elbow-wrist)*.078;
        p1=wrist;
        width=vec2f(sleeve);
        ink=mix(rim*.72,ivory,cuff);
        gleam=cuff*(.32+.74*light);
    }else if bit<10u {
        p0=wrist-.044*normalize(tips-wrist);
        p1=tips+.081*normalize(tips-wrist);
        width=vec2f(.083,.068);
    }else if bit<12u {
        p0=hip-.065*normalize(leg);
        p1=knee+.089*normalize(leg);
        width=vec2f(.174-.027*u+.012*cos(theta*4.+6.*u));
        let stripe=pow(abs(cos(theta)),34.);
        ink=mix(dark,ivory,.61*stripe);
    }else if bit<14u {
        p0=knee-.07*normalize(foot-knee);
        p1=foot+.04*normalize(foot-knee);
        width=vec2f(.169-.067*u+.012*cos(24.*u+theta*3.));
        ink=mix(dark,rim,.56*cuff);
    }else if bit<18u {
        let sole=bit>=16u;
        p0=sneaker-.17*toe-vec3f(.0,select(.0,.062,sole),.0);
        p1=p0+toe*.46;
        width=vec2f(.116,select(.12-.073*u,.039,sole));
        ink=select(mix(ivory,rim,.74*step(.76,u)),ivory,sole);
        gleam=select(.0,.31+.36*light,sole);
    }else if bit<20u {
        p0=foot-vec3f(0.,.061,0.);
        p1=foot+vec3f(0.,.115,0.);
        width=vec2f(.101);
        ink=rim*.44;
    }else if bit<22u {
        across=front;
        p0=head+.144*s*axis;
        p1=head+.28*s*axis;
        width=vec2f(.094);
        ink=mix(sky,dark,smoothstep(.67,.83,u));
        gleam=.39+.57*light;
    }else{
        p0=wrist;
        p1=wrist+.09*front-.062*s*axis;
        width=vec2f(.048);
    }
    let direction=normalize(p1-p0);
    let y=normalize(cross(across,direction));
    let x=cross(direction,y);
    let section=width*cap*vec2f(cos(theta),sin(theta));
    let p=mix(p0,p1,u)+x*section.x+y*section.y;
    return Facet(p,ink,vec3f(9.,gleam,f32(bit)));
}

@vertex fn skin(@builtin(vertex_index) a:u32,@builtin(instance_index) instance:u32)->Surface {
    let off=Surface(vec4f(0.,0.,1.,1.),vec3f(0.),vec3f(0.),vec2f(0.),vec3f(0.),vec4f(0.));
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
    var oceanInk=.0;
    if id<1024u && m.form==SEA {
        g=curtain(id,u,h,m);
        uv=vec2f(u,(f32(id%512u)+h)/512.);
    }else if id<1024u {
        let b=id/128u;
        if f.x>.0001 {
            let flight=wings(m);
            g=split(b,s,q,u,v,m);
            if flight>.005 {g=blend(g,feather(b,s,q,u,v,m,deck),flight);}
        }
        if f.y>.0001 {
            let f2=script(b,s,q,u,v,m,deck);
            let pair=duet(m);
            if f2.light.z<.025 && f.y>.98 && groove(m)<.03 && fault(m)+garden(m)+street(m)+pair+cut(m)<.03 {return off;}
            var spell=f2;
            if cut(m)>.71 && street(m)<.44 {
                let grip=gesture(0u,deck).x;
                if (id>=256u || grip+unspoken(m)<.023) && f.y>.981 {return off;}
                let wire=cord(id%256u,u,h,m);
                let appear=max(smoothstep(.021,.41,grip)*conductor(m),unspoken(m));
                spell=Facet(wire.p*appear,wire.color*appear,wire.light);
            }
            if pair>.001 {spell=blend(f2,split(b,s,q,u,v,m),pair);}
            g=blend(g,spell,f.y/(f.x+f.y));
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
            let teeth=cut(m)*(1.-street(m));
            if teeth>.001 {setpiece=blend(setpiece,grin(id,u,h,m,deck),teeth);}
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
        let glass=vault(m);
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
            let mass=plant;
            g=blend(g,blossom(b,s,q,u,v,m,deck),mass);
            material*=1.-mass;
            print=mass*(f.y+.74*f.w+f.z*(1.-smoothstep(.12,.42,m.phrase.z)));
        }
        oceanInk=storm(m);
        if oceanInk>.001 {
            g=blend(g,tideSheet(b,s,q,u,v,m),oceanInk);
        }
        oceanInk-=chimes(m)*wings(m)*f.z;
    }else if fault(m)>.72 {
        let child=id-1024u;
        if fast(m)<.42 {
            if child>=1008u {return off;}
            g=bank(child,u,h,m);
            uv=vec2f(u,(f32(child%4u)+h)*.25);
        }else{
            if visage(m)<.035 {return off;}
            g=portrait(child,u,h,m);
            uv=vec2f((f32(child%4u)+u)*.25,(f32(child/4u)+h)/256.);
        }
    }else if vault(m)>.72 {
        let child=id-1024u;
        g=watcher(child,u,h,m);
        let arc=select((f32(child%256u)+h)/256.,(f32(child)+h)/512.,child<512u);
        uv=vec2f(u,arc);
    }else if groove(m)>.72 {
        g=jewel(id-1024u,u,h,m);
        uv=vec2f(u,(f32(id%128u)+h)/128.);
    }else if street(m)>.71 {
        if id>=1792u {g=overpass(id-1792u,u,h,m);}
        else {g=dancer(id-1024u,u,h,m,stage.decks[deck].clock.y);}
        uv=vec2f(u,(f32(id%32u)+h)/32.);
    }else if garden(m)>.71 && id<1408u {
        let k=id-1024u;
        if f.z>.23 {return off;}
        g=foliage(k/48u,k%48u,u,h,m);
    }else if id<1152u {
        let flight=f.x*wings(m)+murmur(m);
        let sound=chimes(m)*f.z;
        let b=(id-1024u)/16u;
        if cut(m)>.71 && street(m)<.44 && echoOf(deck)*f.z>.01 {
            let wire=cord(id-1024u,u,h,m);
            let appear=smoothstep(.01,.6,echoOf(deck));
            g=Facet(wire.p*appear,wire.color*appear,wire.light);
        }else if flight>.38 {
            g=body(b,id%16u,u,h,m);
            g.p=mix(formation(b,m).xyz,g.p,smoothstep(.38,.86,flight));
            g.color*=flight;
        }else if sound>.51 {
            g=suspension(b,id%16u,u,h,m);
            g.p=mix(resonator(b,m).xyz,g.p,smoothstep(.51,.89,sound));
            g.color*=sound;
        }else {return off;}
        uv=vec2f(u,0.);
    }else if id<1280u {
        let strength=(1.-duet(m))*(1.-groove(m))*(1.-street(m))*(f.y+f.z*cut(m))*(1.-.78*conductor(m)*bridge(m));
        if strength<.025 {return off;}
        let j=id-1152u;
        let x=(f32(j%4u)+h)*.5-1.;
        if cut(m)>.71 && street(m)<.44 {
            g=stamp(j,u,h,m);
        }else {g=typebar(j/16u,j%16u,u,h,m,deck);}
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
        if garden(m)>.71 {
            if emergence(m)<.018 {return off;}
            let id2=id-1408u;
            let rank=id2%256u;
            let row=select((f32(rank)-144.+h)/112.,(f32(rank)+h)/144.,rank<144u);
            uv=vec2f(u,select((f32(id2%32u)+h)/32.,row,id2<512u));
            g=luna(id2,u,h,m);
        }else if duet(m)*(1.-f.z+f.z*max(smoothstep(.69,.9,m.memory),exchange(m)))>.13 {
            let child=id-1408u;
            g=carp(child,u,h,m,deck);
            uv=vec2f(u,f32(child%320u)+h);
        }else if storm(m)>.51 {
            g=windblown(id-1408u,u,h,m);
            uv=vec2f(u,0.);
        }else if ocean(m)>.044 && f.x+f.w>.65 {
            let child=id-1408u;
            if child>=320u && (ocean(m)<.48 || m.lens.y<.44) {return off;}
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
    // Keep the soloist in frame as the surrounding ranks retract.
    let reveal=m.lens.y;
    if reveal<.999 && m.form!=SEA {
        var rank=f32(id/128u)/8.;
        if id>=1024u {
            rank=.0;
            if m.form==BOTANY && id<1408u {rank=f32((id-1024u)/48u)/8.;}
            if m.form==FLIGHT {rank=f32((id-1024u)/16u%8u)/8.;}
            if m.form==ALLOY || m.form==PRISM {rank=.42;}
        }else if m.form==NIGHT || m.form==PORTRAIT || m.form==IRIS || m.form==TIDE || m.form==PRISM {
            rank=.29+.58*rank;
        }else if m.form==THREAD {rank=.0;}
        var show=smoothstep(rank-.04,rank+.115,reveal);
        if m.form==BOTANY && id<1408u {
            show*=smoothstep(.025,.104,reveal);
        }
        if show<.003 {return off;}
        g.color*=show;
        if m.form==BOTANY && id<1408u {
            let w=select((id-1024u)/48u,id/128u,id<1024u);
            g.p=mix(stem(w,m),g.p,show);
        }
    }
    let p=centre(g.p,m);
    return Surface(screen(p),p,g.color,uv,g.light,vec4f(material,print,oceanInk));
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
    let atlas=.42*r.x-.53*r.y+.57*r.z;
    let silk=pow(max(0.,1.-abs(atlas+.18)),13.);
    let panel=smoothstep(.86,.96,sin(3.*r.x+8.*r.y+.7*r.z));
    let blackSteel=vec3f(.0006,.00089,.0031)+reflection*.016;
    let blue=vec3f(.012,.061,.16)*(.07+.71*silk);
    let window=smoothstep(.54,.61,abs(r.y))*smoothstep(.19,.42,-r.x);
    let arcLamp=pow(max(.0,1.-abs(r.z+.16*r.x-.54)),33.);
    let whiteHot=vec3f(.77,.89,1.17)*(.29*white+.21*panel*silk+.078*rim+.77*arcLamp+.41*window);
    let ridged=pow(max(.0,1.-abs(2.*abs(f.uv.y)-.86)),7.);
    let inlay=f.dye*(.81*ridged+.14+.52*edge)*pow(max(.0,f.finish.y),2.13);
    let trim=pow(abs(f.uv.y),14.);
    let seam=step(.65,f.finish.z)*pow(max(.0,1.-abs(f.uv.y+.53)),31.);
    let brushed=.72+.23*dust(vec2f(f.uv.x*114.,f.uv.y*401.));
    let grazing=vec3f(1.,.98,.82)*(.027*trim+.6*seam)*brushed;
    let steel=(blackSteel+blue+whiteHot)*f.finish.z+inlay*1.8+f.dye*.03*rim+grazing;
    let crest=pow(.5+.5*cos(f.uv.x*82.+4.*f.uv.y),44.);
    let relief=1.+glass*.63*crest*edge;
    let ink=f.dye*((1.-.62*glass)*diffuse+f.finish.y)*groove*relief+
        (spec+.042*streak*grain)*glass*f.finish.z+.09*flash*flash*f.finish.z;
    let shade=.9+.1*dust(floor(f.pixel.xy));
    let lacquer=f.dye*(diffuse*.51+f.finish.y*3.82)+
        f.finish.z*(.88*vec3f(.36,.53,1.)*white+rimLight*.23+vec3f(1.,.043,.019)*black*.54+.073*rim+.19*edge*strip);
    var lit=mix(mix(ink,steel,chrome),lacquer,select(0.,1.,abs(f.finish.x-3.)<.001 && f.material.x<.001));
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
        let details=(.036+f.finish.y)*vec3f(.81,.89,1.)*(.064*beveled+.8*trim);
        let gloss=f.dye*(.021+.33*strip+1.13*f.finish.y+black*.41)+(.087*rimLight+.24*white)*(.053+f.finish.y);
        lit=mix(lit,gloss+details,-f.material.x);
    }else if abs(f.finish.x-3.25)<.001 {
        let top=f.uv.x;
        let dx=abs(f.finish.z);
        let gums=step(1.38,dx);
        let rimmed=pow(dx/(1.+1.54*gums),5.);
        let edge=pow(max(.0,1.-top),18.);
        let polish=sin(4.6*f.finish.z+1.7*top);
        let scuff=.6+.4*dust(floor(f.pixel.xy));
        let stain=cloud(vec2f(top*4.,f.finish.z*7.));
        let reflection=vec3f(.61,.77,1.05)*(.043*strip+.29*silk+.16*arcLamp);
        let ice=vec3f(1.39,1.29,.94);
        let red=vec3f(1.06,.002,.007);
        let groove=abs(dx-abs(3.36*top-1.14));
        let grid=step(.154,top)*step(top,.53)*(1.-smoothstep(.045,.132,groove));
        let print=step(.67,f.dye.g)*grid;
        let glaze=f.dye*(.037+.18*diffuse+.38*pow(abs(n.z),4.)+.042*polish);
        let stainLight=mix(.67,1.06,stain);
        let tooth=glaze*(1.-.57*rimmed)*stainLight+.49*ice*edge+reflection;
        let inflame=pow(max(.0,f.finish.y),2.);
        let sign=mix(red*.022,red*4.6,min(1.,inflame*4.1));
        let bone=mix(tooth,sign,print)+ice*(.78*white+.096*rim);
        let furrow=pow(.5+.5*sin(664.*dx+3.2*top),6.);
        let embers=red*exp(-53.*abs(top-.21))*(.73+furrow*.79);
        let lip=f.dye*(.12+.64*diffuse+.14*black+.81*silk)*scuff+.19*reflection+embers;
        let spark=ice*(.29*flash+1.41*white*scuff+.035*rim);
        lit=mix(bone,lip,gums)+spark*(.41+f.finish.y*1.86)+red*f.finish.y*mix(.29,.93,gums);
    }else if f.finish.x>14.9 {
        let weave=.43+.31*dust(floor(f.uv*vec2f(781.,1091.)))+.26*sin(1431.*f.uv.y+3.*f.uv.x);
        let silk=vec3f(1.,.47,.14)*weave;
        let sheen=vec3f(.24,.036,.083)*(.62*rim+.13*strip)*(.57+.46*weave);
        lit=f.dye*(.12+.71*diffuse+.27*weave)+silk*f.finish.y+sheen*f.finish.z;
    }else if f.finish.x>13.5 {
        let age=f.finish.y;
        let flare=f.finish.z;
        let side=step(.27,f.uv.y)*step(f.uv.y,.73);
        let edge=exp(-61.*abs(f.uv.y-.37));
        let ribs=pow(max(.0,.5+.5*cos(TAU*64.*f.uv.x)),6.);
        let paint=f.dye;
        let pipe=vec3f(.31,.51,.89)*(.062*strip+.12*white+.17*arcLamp+.017*rim);
        let top=vec3f(.001,.002,.004)*(.41+diffuse)+.34*pipe;
        let lamp=paint*pow(age,2.02)*(.013+.81*edge+1.54*side*flare+.034*ribs);
        let accent=vec3f(1.21,1.29,1.37)*white*age;
        lit=top+lamp+accent*.19;
    }else if f.finish.x>12.86 {
        let weight=f.finish.y;
        let u=f.uv.x;
        let v=f.uv.y;
        let random=dust(floor(f.uv*vec2f(467.,701.)));
        let glitter=dust(floor(f.pixel.xy));
        let line=pow(.5+.5*sin(v*TAU*183.),8.);
        let grain=pow(max(.0,glitter),3.)*.44+.19*random;
        let cheek=pow(max(.0,dot(n*sign(dot(n,eye)),normalize(vec3f(.37,.83,.47)))),1.43);
        let stroke=.014+1.13*grain+.56*line;
        let contour=pow(abs(dot(n,eye)),2.);
        let ink=vec3f(.001,.002,.004);
        let bronze=vec3f(1.69,.177,.008);
        let flare=pow(max(0.,.67-abs(u-.49)),5.)*f.finish.z;
        let face=f.dye*stroke*(.006+.83*cheek+.024*contour+.21*rim);
        let fire=bronze*(.21*rim+.21*f.finish.z+.081*line)*stroke;
        let fade=smoothstep(.32,.78,weight+.28*random-.17);
        let dissolve=weight*.87+.19*line-.38*pow(1.-weight,2.);
        if random>dissolve+.11 {discard;}
        lit=ink+(face+fire+flare)*fade;
    }else if f.finish.x>11.88 {
        let u=f.uv.x;
        let v=f.uv.y;
        let power=f.finish.y;
        let frost=vec3f(.68,1.09,1.38);
        let brass=vec3f(1.49,.38,.034);
        let ink=vec3f(.0004,.0009,.0021);
        if f.finish.x<12.23 {
            let pupil=f.finish.z;
            let angle=v*TAU;
            let brush=vec2f(cos(angle),sin(angle));
            let noise=cloud(brush*17.+u*4.1);
            let vein=cloud(brush*74.+noise*3.+u*16.);
            let rib=pow(max(.0,.5+.5*sin(238.*angle+11.*noise+42.*u)),4.);
            let halo=exp(-64.*abs(u-.421));
            let line=exp(-128.*abs(u-pupil));
            let penumbra=1.-smoothstep(.33,.435,u);
            let field=pow(max(.0,noise),1.56)*(.038+.62*vein+.51*rib);
            let needle=pow(max(.0,.5+.5*sin(271.*angle-27.*u-13.*vein)),8.);
            let fibers=.81*field+.119*needle;
            let rays=(.48+2.83*power)*fibers*f.dye;
            let glass=rays+brass*(.68*line+.16*halo+.021*grain);
            let metal=f.dye*(.073*strip+.11*silk+.034*rim);
            let iris=mix(metal,glass,penumbra);
            let lens=mix(ink,iris,smoothstep(pupil-.002,pupil+.006,u));
            let reflection=vec3f(.81,.98,1.21)*(.27*pow(abs(r.x),17.)+.21*white+.29*arcLamp);
            let pupilUV=vec2f(cos(angle),sin(angle))*u;
            let lamp=length((pupilUV-vec2f(-.109,.077))*vec2f(.57,1.61));
            let window=pow(max(0.,1.-lamp),54.);
            let scuff=pow(max(.0,.5+.5*cos(618.*angle+12.*noise)),9.);
            let rotation=pow(max(.0,.5+.5*cos(61.*angle+4.*noise)),4.);
            let flashMetal=frost*(.24*scuff+.38*rotation)*power*penumbra*step(pupil,u);
            let shield=(.057+.12*noise)*step(pupil,u)+.027;
            lit=lens+reflection*shield+window*frost*1.71+f.dye*(.26+power)*halo+flashMetal;
        }else{
            let socket=pow(abs(2.*fract(16.*v)-1.),16.);
            let strip=exp(-73.*abs(u-.081));
            let bezel=exp(-118.*abs(u-.217));
            let joint=pow(.5+.5*cos(u*94.+.13),4.);
            let polish=frost*(.066*white+.041*arcLamp+.037*rim+.072*silk);
            let armor=ink+polish+.041*f.dye*joint*power;
            let light=pow(max(0.,cos(407.*v+4.*u)),9.);
            let lip=smoothstep(.33,.36,u)*(1.-smoothstep(.49,.53,u));
            let seam=pow(.5+.5*cos(TAU*64.*v),13.);
            let lamp=f.dye*(.32+1.74*power)*(strip+.28*bezel+.031*socket+.58*lip*seam);
            lit=armor*(1.-.96*socket)+lamp+.089*frost*light*rim;
        }
    }else if f.finish.x>10.86 {
        let u=f.uv.x;
        let v=f.uv.y;
        let ray=step(11.32,f.finish.x);
        let energy=f.finish.y;
        let whiteHot=vec3f(1.42,1.21,.84);
        let slit=pow(max(.0,1.-abs(r.x+.14*r.z-.64)),23.);
        let lamp=pow(.5+.5*cos(TAU*45.*v),4.)*exp(-34.*abs(u-.22));
        let stud=exp(-41.*abs(fract(u*17.)-.5))*.49;
        let metallic=.71*silk+.27*rim+.49*white+.26*black;
        let glow=f.dye*(.027+.39*metallic+.89*energy);
        let rimmed=whiteHot*(.041*strip+.31*white+.18*arcLamp+.68*slit);
        let corona=pow(max(0.,1.-abs(u-.21)),17.);
        let frame=glow+rimmed+whiteHot*lamp*(1.54+3.7*energy)+corona*f.dye*energy;
        let edge=pow(abs(v),6.);
        let stripe=f.dye*(.017+.12*diffuse+.93*energy)*(.31+.69*metallic+.41*edge);
        let flare=1.49*stripe+whiteHot*(.19*stud+.089*slit)*(.16+energy);
        lit=mix(frame,flare,ray);
    }else if f.finish.x>9.8 {
        let p2=p.xz;
        let tile=fract(p2*vec2f(1.76,2.81));
        let groove=smoothstep(.93,.98,max(tile.x,tile.y));
        let puddle=cloud(p2*vec2f(7.,3.))+.38*cloud(p2*vec2f(24.,31.));
        let glint=pow(max(.0,puddle-.04),3.);
        let track=exp(-abs(abs(p.x)-2.24)*83.);
        let flag=smoothstep(.87,.93,fract(p.z*1.97));
        let lanes=step(2.54,abs(p.x))*flag;
        let arrow=vec3f(1.43,.46,.068)*(.52*track+.24*lanes);
        let road=dust(floor(p2*vec2f(161.,287.)));
        let clear=cloud(p2*vec2f(.91,2.71)+.61*puddle);
        let glaze=.013+.68*glint*(.37+.63*road);
        let light=vec3f(1.16,.74,.45)*exp(-abs(abs(p.x)-1.71)*6.)*clear*clear*road;
        let wash=(f.dye*glaze+light*.71)*(1.-.74*groove);
        lit=(wash+arrow)*max(.031,1.-f.finish.z*.79);
    }else if f.finish.x>9.35 {
        lit=f.dye*(.21+.27*diffuse+f.finish.y*3.27)+.033*rimLight+.067*rim;
    }else if f.finish.x>8.8 {
        let tag=f.finish.z;
        let visor=1.-step(.1,abs(tag-2.));
        let blue=vec3f(.031,.22,1.49);
        let red=vec3f(1.21,.004,.096);
        let glaze=mix(red,blue,.5+.5*n.x);
        let piping=glaze*(.086*silk+.41*rim+.23*white+.031*strip);
        let shade=.073+.54*diffuse+f.finish.y;
        let gleam=pow(max(.0,1.-abs(.4*r.x+r.y-.56)),41.);
        let spark=vec3f(.39,.78,1.24)*(.71*gleam+.29*rim+.17*panel*white);
        let gloss=mix(.063,.49,visor);
        let weave=dust(floor(f.uv*vec2f(176.,221.)));
        let seam=pow(max(.0,cos(39.*f.uv.y)),19.);
        let denim=step(9.91,tag)*step(tag,13.32);
        let visorEdge=exp(-98.*abs(f.uv.x-.46))*visor;
        let cuff=step(5.83,tag)*step(tag,7.35);
        let stripes=pow(.5+.5*cos(71.*f.uv.x),9.)*step(.61,f.uv.x)*cuff;
        let frost=vec3f(.76,1.13,1.48);
        let thread=.19*stripes+.023*seam*denim;
        let trim=frost*thread+.57*visorEdge*blue;
        lit=f.dye*shade*(.71+.26*weave)+.7*piping+gloss*spark+trim+.12*vec3f(.89,.44,.33)*flash;
    }else if f.finish.x>7.7 {
        let u=f.uv.x;
        let v=f.uv.y;
        let body=step(8.174,f.finish.x);
        let aft=step(8.05,f.finish.x);
        let light=f.finish.y;
        let torn=f.finish.z;
        let chalk=vec3f(1.61,1.37,.88);
        let gold=vec3f(1.77,.51,.019);
        let night=vec3f(.0019,.0017,.0064);
        let uv=f.uv;
        let pore=dust(floor(uv*vec2f(197.,162.)));
        let river=cloud(uv*vec2f(22.,17.));
        let centre=mix(vec2f(.64,.423),vec2f(.568,.54),aft);
        let q=(uv-centre)*vec2f(1.11,.82);
        let d=length(q)+.006*(river-.5);
        let ring=step(.119,d)*step(d,.143);
        let shell=smoothstep(.07,.086,d);
        let iris=pow(max(.0,1.-abs(d-.052)*37.),3.);
        let spot=exp(-77.*length(q+vec2f(.029,-.03)));
        let line=abs(sin(PI*15.*v+.43*u+.43*river));
        let vein=1.-smoothstep(.027,.22,line);
        let oil=.35*river+.32*pow(1.-line,3.);
        let crest=.5+.5*cos(107.*u+11.23*v+4.*river);
        let trim=smoothstep(.73,.88,u+.036*line);
        let lace=pow(.5+.5*cos(PI*30.*v+.74*u),5.);
        let tail=pow(.5+.5*cos(16.44*u+1.41*river),6.);
        let web=(.027+.81*pow(u,2.)+.39*tail)*(.4+.69*oil+.21*crest+.48*pore);
        let glass=f.dye*web*(.61+light);
        let accent=chalk*(.093+.41*lace)*step(.782,u)*step(u,.837);
        let membrane=mix(glass,night,trim*.96)+accent;
        let ribbon=pow(max(0.,1.-abs(u-.943+.041*line)*66.),3.);
        let stained=mix(membrane,night,.83*vein)+gold*(.67*ribbon+.063*vein);
        let eye=mix(night,gold*.86,shell)+iris*f.dye*.64+chalk*spot;
        let lid=mix(eye,night,ring);
        let wing=mix(lid,stained,smoothstep(.145,.163,d));
        let tuft=pow(.5+.5*cos(67.*u+2.3*v),7.);
        let skeleton=f.dye*(.29+diffuse)+gold*(.28*rim+.096*tuft);
        let shine=vec3f(.3,.71,.99)*(.13*white+.089*strip+.027*rim);
        let note=pow(max(.0,light-.83),2.);
        let hilt=chalk*(vein*.56+ring*.91+trim*.39);
        let crown=mix(wing+hilt*note,skeleton,body)*(.73+.32*pore)+shine;
        let dots=length(fract(vec2f(u*38.,v*27.))-.5);
        let foil=1.-smoothstep(.22,.44,dots);
        let dye=vec3f(1.52,.31,.083);
        let jet=.12+.67*vein+.16*pow(crest,4.)+step(d,.144)*.91+.39*ribbon;
        let ink=mix(vec3f(.002),dye,.77*foil+.19*step(.83,pore));
        let fragments=(jet+foil*.66)*ink+chalk*.52*ring+stained*.37+gold*body;
        lit=mix(crown,fragments,torn);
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
        let fin=step(136.,y);
        let uv=vec2f(23.*x,y*.319);
        let scaleLine=length(fract(uv+vec2f(.5*floor(uv.y),0.))-.5);
        let shell=(1.-smoothstep(.018,.064,abs(scaleLine-.396)))*smoothstep(.31,.51,fract(uv.x));
        let vein=.5+.5*cos(3.71*y+.27*sin(12.*x+.32*y));
        let spangle=step(.81,dust(floor(uv)))*shell;
        let glaze=pow(max(.0,.51+.49*sin(11.*n.x+5.2*n.y+11.*x)),5.);
        let iridescence=mix(vec3f(.21,.71,1.11),vec3f(1.76,.57,.044),smoothstep(.19,.86,f.dye.r-f.dye.b));
        let foil=mix(f.dye,pearl,(scale*.51+.13*fin*vein*vein)*(1.-black));
        let glint=white*.34+rim*.34+.42*flash+.14*strip;
        let gild=spangle*.33+.095*shell+.093*glaze;
        let shimmer=mix(gild,vein*.12*glaze,fin);
        let eyeLight=black*pow(max(.0,dot(n,normalize(vec3f(-.23,.41,.83)))),62.);
        lit=foil*(.027+.93*diffuse+f.finish.y)*(.52+.46*barb+.18*vein)+
            f.finish.z*(glint*pearl*.61+shimmer*iridescence)*(1.-black)+eyeLight*2.2;
    }else if f.finish.x>3.5 && f.material.x==0. {
        let x=f.uv.x;
        let y=f.uv.y;
        let t=f.finish.x-4.;
        if f.pixel.y>.734*stage.view.y {discard;}
        let tail=select(.34-.12*x,.78,y>=296.);
        let fin=select(.72-.25*x,select(.047*(1.-x),tail,y>=272.),y>=200.);
        let mass=select(fin,x,y<128.);
        let uv=vec2f(x*93.,y*.81);
        let flakes=dust(floor(uv*1.91));
        let wash=cloud(uv*.083)+.49*cloud(uv*.29);
        let mist=clamp(.19+mass+.34*(wash-.75)-1.13*t,.0,1.);
        if mist<flakes*.144 {discard;}
        let mottle=cloud(uv*.47);
        let vein=pow(1.-abs(sin(19.*x+.067*y+wash*8.1)),3.);
        let fleck=pow(max(.0,flakes),53.);
        let cell=length(fract(uv*1.91)-.5);
        let spot=exp(-cell*7.7)*fleck;
        let edge=1.-smoothstep(.0,.24,mist);
        let cold=vec3f(.016,.42,1.18);
        let fire=vec3f(1.68,.87,.27);
        let moon=vec3f(.77,.83,.86);
        let under=.18+.87*diffuse;
        let luminous=cold*(.52*rim+.043*white+.063*flash)*f.finish.y;
        let quartz=(.14*vein+.33*pow(mottle,5.)+.083*edge)*cold;
        let sky=mix(cold,fire,smoothstep(.36,.81,wash));
        let glint=sky*f.finish.z*(3.1*spot+.063*edge+.092*rim*wash);
        let ridge=moon*.26*pow(abs(dot(n,normalize(vec3f(-.46,.83,.28)))),11.);
        lit=f.dye*under*(.34+.64*wash)+luminous+glint+quartz*f.finish.z+ridge;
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
        let lamps=pulse*floorLight*(.08+f.finish.y*.81);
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
    if abs(f.finish.x-2.11)<.002 && f.material.z<.29 {
        let u=f.uv.x;
        let v=f.uv.y;
        let seedling=f.finish.z;
        let grain=dust(floor(f.uv*vec2f(680.,97.)));
        let flow=7.4*v-.79*sin(4.*u+.74*v)+.14*grain;
        let spine=exp(-27.*abs(v));
        let veins=pow(.5+.5*cos(5.24*flow),8.);
        let drop=pow(.5+.5*sin(55.*u-flow*3.61),28.);
        let sun=vec3f(1.67,.82,.37);
        let strip=pow(max(.0,1.-abs(dot(n,normalize(vec3f(.52,.69,.65))))),3.);
        let sheen=.093+.46*diffuse+.23*strip+.63*f.finish.y;
        let ivory=vec3f(1.27,1.04,.81);
        let pale=pow(max(.0,u-abs(v)*.046),5.);
        let magenta=vec3f(.64,.019,.031);
        let striation=pow(.5+.5*sin(12.*flow+.77*u),9.);
        let veinInk=.038*striation+spine*.092+.103*veins*seedling;
        let rouge=mix(f.dye,magenta,.21*veins);
        let wash=mix(rouge,ivory,.73*pale+veinInk);
        let backlight=pow(abs(dot(n,normalize(vec3f(.13,.96,-.25)))),4.);
        let velvet=.46+.54*smoothstep(.17,.94,u)+.31*backlight;
        let glaze=wash*sheen*velvet*(.81+.19*grain);
        let bright=pow(abs(v),13.)+.86*pow(u,9.);
        let edgeLight=sun*(.049+.26*f.finish.y)*(bright+.18*veins+.18*spine);
        let starch=white*.017+rim*.064+.096*drop*veins;
        let bulbs=pow(dust(floor(f.uv*vec2f(86.,22.))),91.);
        let moss=length(fract(f.uv*vec2f(86.,22.))-.5);
        let dew=bulbs*exp(-6.2*moss)*saturate(.31+strip*1.7);
        let root=pow(1.-u,3.)*sun*(.91+1.43*f.finish.y);
        lit=glaze+edgeLight+starch+root+ivory*dew*2.84;
    }
    let flight=1.-smoothstep(.016,.18,abs(f.finish.x-2.46));
    if flight>.0 {
        let u=f.uv.x;
        let v=f.uv.y;
        let spine=1.-smoothstep(.006,.085,abs(v));
        let shaft=.5+.5*cos(157.*u-4.36*abs(v)+2.1*v*v);
        let ink=vec3f(.003,.007,.013);
        let gold=vec3f(1.38,.55,.056);
        let apex=exp(-abs(u-.77)*87.);
        let wash=pow(.5+.5*sin(7.1*u+r.z*1.21+2.7*v),4.);
        let paint=mix(ink,f.dye,.72+.28*shaft);
        let shell=.063+.84*diffuse+.63*f.finish.y;
        let gleam=gold*(.17+1.21*f.finish.y)*(.16*spine+.54*apex+.084*wash+.22*rim);
        let line=pow(max(.0,shaft),7.)*rim;
        let dusting=pow(dust(floor(vec2f(241.*u,33.*v))),24.);
        let detail=paint*shell+gleam+.083*strip*shaft+gold*(line*.31+dusting*.13)*f.finish.y;
        lit=mix(lit,detail,flight);
    }
    if f.material.w<-.001 {
        let u=f.uv.x;
        let frost=1.-smoothstep(.19,.64,f.finish.x);
        let intensity=f.finish.y;
        let rim=pow(abs(f.uv.y),7.);
        let gold=vec3f(1.81,.74,.093);
        let glint=pow(max(.0,1.-abs(r.y-.34+.17*r.z)),8.);
        let groove=pow(.5+.5*cos(33.*u+2.*f.uv.y),14.);
        let source=exp(-abs(u-.55)*7.);
        let brass=gold*(.007+.11*rim+.94*white+.17*strip+.061*glint+.69*intensity*intensity);
        let bands=pow(.5+.5*cos(77.*r.z+8.8*u+1.13*r.x),13.);
        let fire=vec3f(1.32,.48,.031)*bands;
        let pearl=vec3f(.63,1.38,1.64)*(.22*white+.17*strip+.041*glint);
        let lamp=f.dye*(.041+.61*glint+1.57*intensity+4.2*source*intensity);
        let jewel=lamp+fire*(.023+.51*intensity)+pearl+.026*rim+gold*groove*.022;
        let bright=vec3f(.54,.91,1.31)*pow(max(.0,intensity),2.2)*.79;
        lit=mix(lit,mix(brass,jewel+bright,frost),-f.material.w);
    }else if f.material.w>.001 {
        let u=f.uv.x;
        let q=f.finish.z;
        let paper=vec3f(1.33,1.095,.71);
        let gold=vec3f(1.44,.48,.039);
        let swash=.38*sin(17.*u+q*21.)+.17*sin(43.*q-34.*u);
        let razor=sin(347.*q+8.*swash+5.*u);
        let fine=.5+.5*sin(741.*q+7.*swash+15.*u);
        let grains=dust(floor(f.pixel.xy*.57));
        let ink=vec3f(.001,.004,.009);
        let line=smoothstep(.6,.86,razor);
        let fold=.46*diffuse+.15*rim+.26*f.finish.y+.04;
        let wash=f.dye*fold*(1.16+.34*swash+.093*fine);
        let edge=pow(abs(f.uv.y),18.);
        let salt=f.finish.y+.14*swash+.14*grains+.13*cloud(9.*p.xy+f.uv.x*11.);
        let foamCap=smoothstep(.77,.83,salt)*smoothstep(.36,.78,u);
        let trace=mix(f.dye*.17,paper,clamp(.073+.43*f.finish.y,.018,.7));
        let brush=mix(wash,trace,line*(.12+.34*fine));
        let surface=mix(brush,paper,.89*foamCap);
        let foam=mix(surface,ink,.57*edge)+gold*.096*rim*line+.061*paper*pow(max(.0,razor),36.);
        lit=mix(lit,foam*(.76+.26*grains),f.material.w);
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
    let stamp=pulse(m,along*.71);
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
    let amount=conductor(m)*strength.x*(1.-unspoken(m));
    if amount<.2 {return blank();}
    let u=f32(a)/512.;
    let h=seed(id);
    let head=playhand(320u*hand+40u*g,1.,0.,m,deck).p;
    var lead=vec4f(0.);
    for(var i=0u;i<8u;i++){
        let n=stage.music[deck].melody[i];
        if n.y>.36 && (n.x<lead.x || lead.y==0.){lead=n;}
    }
    let pin=stitch(g%4u,select(.087,.913,hand==1u),m);
    let end=mix(inkwell(lead,1.,.11,.12+f32(g)*.18),pin,cut(m));
    let d=sin(u*PI);
    let tension=.04*sin(PI*11.*u+TAU*lead.z+lead.x*8.)*strength.z;
    let drag=.33*(.21-strength.y)*d;
    let slack=vec3f((h-.5)*.015,drag+tension,-.47*d);
    let p=mix(head,end,u)+slack*d;
    let bolt=pow(max(0.,1.-abs(u-lead.x*3.)),19.);
    let filament=(.037+.44*bolt+.17*strength.z)*(1.-.36*u);
    let color=mix(vec3f(1.63,.012,.009),vec3f(.62,.89,1.34),f32(hand));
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
    let root=stalk(p,u,k,m.flow);
    let v=turn(vec2f(.026+h*.021,0.),TAU*f32(r)/18.);
    var q=root+vec3f(v.x,.0,v.y);
    var ink=vec3f(.007,.016,.023)*(.1+h);
    if r>18u {
        let phase=134.*h;
        let poll=stage.music[m.deck].melody[b];
        let spark=poll.y*.63*exp(-2.6*max(.0,poll.x-.15));
        let key=keyLight(m.deck,id%12u);
        let dim=smoothstep(.21,.78,band(m.deck,id%16u,.13*u));
        let y=turn(vec2f(.09+.21*h+.14*spark+.16*dim,.02*side),phase+u*.41+t);
        let head=.016*vec3f(cos(u*153.),sin(u*256.),sin(u*129.));
        let height=.58+.4*h+.097*key;
        q=p+vec3f(u*y.x,.37*u+u*y.y,height*u)+head*pow(u,31.);
        ink=gold*(.21+spark+.71*key)*(.17+.93*pow(u,26.));
    }
    if r>61u {
        let life=fract(h+.052*m.flow);
        let dir=vec3f(4.*sin(h*52.),3.4+sin(h*11.),4.11*cos(h*27.));
        let petal=p+life*dir;
        let d=.004+.012*pow(seed(id+119u),3.);
        let a0=TAU*u*6.;
        q=petal+d*vec3f(sin(a0),cos(a0),sin(3.*u));
        ink=mix(vec3f(.14,.6,1.01),gold,h)*(.008+.052*pow(seed(id+31u),2.))*life*(1.-life)*3.;
    }
    let sprout=smoothstep(.058+.119*k,.16+.118*k,m.lens.y)*smoothstep(.062,.42,m.bow.w);
    return glow(q,ink*garden(m)*(1.-m.score.z*.5)*sprout,m);
}
fn singing(id:u32,a:u32,m:Music)->Trace{
    let u=f32(a)/512.;
    let h=seed(id);
    let strand=f32(id)/768.;
    let z=u;
    let t=m.flow;
    let m0=column(z,m);
    let theta=TAU*h+9.41*z-.37*t;
    let power=band(m.deck,1u,.68*z);
    let arc=band(m.deck,8u,.85*z);
    let ice=band(m.deck,13u,1.04*z);
    let wave=stage.trace[a];
    let focal=smoothstep(.7,1.55,m.activity.z);
    let die=turn(vec2f((.049+power*.16+.15*ice+.13*arc)*strand,0.),theta);
    let jitter=(vec3f(seed(a+671u*id),seed(a+579u*id),seed(a+891u*id))-.5)*pow(h,6.)*.36;
    let loud=smoothstep(.07,.43,power+arc*.47);
    let p=m0+vec3f(die.x,die.y+.064*sin(28.*z+theta*2.),.16*cos(theta))+
        vec3f(.21*wave.z,(.13+.31*h)*wave.x,.25*wave.y)*(.51+arc)+jitter;
    let dye=mix(vec3f(.36,1.27,.029),vec3f(1.52,.024,.045),focal);
    let white=vec3f(1.24,.97,.74);
    let ink=mix(dye,white,pow(1.-strand,10.));
    return glow(p,ink*(.017+.064*pow(h,4.))*(.24+.86*loud)*m.score.w,m);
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
fn stardust(id:u32,a:u32,m:Music)->Trace{
    let mist=constellation(m);
    let row=id%640u;
    let salt=seed(1531u+id);
    let micro=f32(a%8u)/7.;
    let grain=seed(a/8u+23467u*id);
    let u=(f32(a/8u)+salt)/65.;
    let h=seed(id*131u+a/8u);
    let part=leviathan(row,u,h,m,m.deck);
    let head=part.p;
    let coord=f32(row%320u);
    let tip=select(select(.31,.97,coord>=200.),1.-u,coord<128.);
    let claim=smoothstep(.02,.77,mist+.63*tip);
    let v=.112*m.flow;
    let theta=salt*TAU+2.83*u+v;
    let spread=pow(grain,2.7)*claim;
    let lit=band(m.deck,6u+u32(grain*8.),.46*(1.-u));
    let extent=mix(.16,1.78,mist);
    let age=extent*spread*(.49+.67*lit)+.071*micro*claim;
    let wake=vec3f(-1.36,.39*sin(2.*head.x+.22*v)+.53*sin(theta),.44*cos(theta))*age;
    let drift=vec3f(.17*cos(3.*theta+v),.48*sin(2.*theta+head.y),.34*sin(theta))*age*age;
    let p=head+wake+drift+vec3f(.0,.0,.014);
    let strength=part.light.y*(.12+.73*lit)*pow(max(.0,sin(PI*micro)),1.44);
    let gold=mix(vec3f(.041,.39,.89),vec3f(1.32,.71,.26),smoothstep(.66,.86,h));
    let weight=.018+.17*pow(salt,8.)+.66*pow(h,14.);
    return glow(p,gold*strength*weight*(.11+.94*mist),m);
}
fn breath(id:u32,a:u32,m:Music)->Trace{
    let h=seed(id+51u);
    let k=seed(id+977u);
    let u=f32(a)/512.;
    let time=m.flow;
    let age=u*1.18;
    let x=.46*sin(.11*time-1.);
    let root=vec3f(x,-.64+.98*sailScale(m),1.31);
    let sound=band(m.deck,7u+id%6u,age);
    let air=band(m.deck,14u,age);
    let curl=.41*sin(1.46*time-6.3*u)+.29*sin(3.2*u+.78*time);
    let phase=4.83*u+1.27*time;
    let angle=phase+1.6*sound+1.81*h;
    let radius=.04+.17*u+.15*air;
    let flow=turn(vec2f(.1+1.34*u,.027),.61*curl+PI*.5);
    let turnWind=turn(vec2f(radius*(.82+sound),0.),angle);
    let wick=vec3f((.06+turnWind.x+curl*.54)*u, .68*flow.y+.62*u,.17*flow.x+turnWind.y);
    let wind=(.072+.58*u)*vec3f(h-.57,.2*(k-.5),k-.5);
    let trail=vec3f(.085*k*sin(u*32.+phase*2.),0.,.12*sin(angle));
    let p=root+wick+wind+trail*(.11+.73*u);
    let gold=mix(vec3f(1.51,.29,.012),vec3f(1.48,1.26,.67),k);
    let quiet=smoothstep(.127,.41,sound+.82*air);
    let vanish=pow(1.-u,2.7);
    let stroke=gold*(.007+.12*pow(h,5.))*quiet*vanish;
    return glow(p,stroke*(.84+.66*sound),m);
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
fn sparksOff(id:u32,a:u32,m:Music)->Trace {
    let j=id/256u;
    let slot=(id/32u)%8u;
    let w=stage.music[m.deck];
    let note=select(w.bass[slot],select(w.melody[slot],w.air[slot],j==2u),j>0u);
    let age=note.x;
    let live=note.y*smoothstep(.46,.91,note.y)*exp(-5.3*max(.0,age-.048));
    if live<.008 || m.score.z<.26 {return blank();}
    let u=f32(a)/512.;
    let h=seed(id);
    let r=seed(id+1411u);
    let row=j*84u+u32(floor(83.9*h));
    let p=bank(4u*row+1u,.641,.0,m).p;
    let angle=TAU*r+.31*age;
    let distance=(.064+age*1.51)*(.38+1.17*h);
    let ray=turn(vec2f(distance*1.43,.16*u*u),angle);
    let dir=vec3f(ray,(h-.29)*distance);
    let flare=step(.79,h);
    let grain=seed(id*541u+a);
    let sharp=dir*(.28+.72*flare+.91*u);
    let trail=sharp+vec3f(.29*grain*grain,.27*grain,.11*grain)*u*distance;
    let wash=vec3f(.58,1.44,.006);
    let color=mix(wash,vec3f(.47,.67,1.13),step(.61,r));
    let blot=(.044+.21*flare)*(.46+2.33*pow(grain,3.));
    return glow(p+trail,color*blot*live*(1.-u),m);
}
fn cinder(id:u32,a:u32,m:Music)->Trace {
    let slice=id%256u;
    let k=f32(slice)/256.;
    let b=slice/32u;
    let race=fast(m);
    let weight=visage(m);
    let t=m.flow;
    let r=seed(id+17u);
    let h=seed(slice+381u);
    let u=f32(a)/512.;
    let strike=hammer(stage.music[m.deck].air[b],.31*u);
    let beat=hammer(stage.music[m.deck].bass[(slice/8u)%8u],.18*u);
    let slip=hammer(stage.music[m.deck].melody[b],.36*u);
    let wind=band(m.deck,slice%16u,.72*u);
    let energy=.39*beat+.79*strike+.36*slip;
    let ember=vec3f(1.73,.19,.009);
    let ice=vec3f(.16,.56,1.17);
    let glowInk=mix(ember,ice,step(.91,r));
    let turning=1.-2.*smoothstep(.47,.86,m.memory);
    if weight>.036 && id<256u {
        let origin=portrait(slice*4u+2u,.86,0.,m).p;
        let pressure=wind+.34*energy+.34*(1.-weight);
        let x=turning*u*(.56+2.37*h+1.17*pressure);
        let roll=cos(4.37*k-.3*t+.81*sin(u*9.4+k*6.3));
        let wisp=vec3f(x,u*roll*(.17+.21*pressure),-.91*u*u);
        let jitter=vec3f(.046,.28,.067)*(seed(id*2121u+a)-.5);
        let p=origin+wisp+u*pressure*jitter*pow(r,3.);
        let grain=pow(seed(712u*id+a),13.);
        let power=weight*(1.-u)*(.036+.22*grain+.36*strike)*(.16+.89*r);
        return glow(p,glowInk*power,m);
    }
    let s=select(-1.,1.,id%2u==0u);
    let arc=(u-.5)*9.;
    let v=sin(k*TAU*5.+1.21*t+.38*arc)+.31*cos(arc*1.34+.71*t);
    let stroke=vec2f(arc,s*(1.74+1.08*h-.77*wind-.51*energy)+.26*v);
    let fade=1.-smoothstep(.217,.91,abs(u-.5));
    let heat=(.22*strike+.046*beat)*(.37+.63*h)*fade*(1.-weight);
    return glow(vec3f(stroke,-.79+1.41*r),glowInk*heat*race,m);
}
fn rafters(id:u32,a:u32,m:Music)->Trace {
    let b=id/96u;
    let upper=id%96u<48u;
    let source=select(stage.music[m.deck].melody[b],stage.music[m.deck].air[b],upper);
    let age=source.x;
    let lift=source.y*smoothstep(.45,1.2,source.y)*exp(-max(.0,age-.046)*select(7.31,13.,upper));
    let room=smoothstep(.22,.36,m.power.x)*m.score.z;
    let energy=lift*room;
    if energy<.009 {return blank();}
    let u=f32(a)/512.;
    let lane=f32((id/2u)%24u)/23.;
    let s=select(-1.,1.,id%2u==0u);
    let k=f32(b);
    let flip=select(-1.,1.,b%2u!=0u);
    let offset=seed(id);
    let tilt=.41+.71*source.z+.84*age;
    let emitter=vec3f(s*(1.43+.072*k),flip*(.41+.31*source.z),.64-.053*k);
    let root=vec3f(.77*s,flip*(.31+.77*lane),-.71);
    let ray=turn(vec2f(5.87,2.94*(lane-.5)),tilt-.7+.39*flip);
    let edge=vec3f(s*ray.x,flip*ray.y,.61+.71*source.z+1.2*lane);
    let beam=mix(emitter,edge,u);
    let screen=vec3f(s*(.47+2.56*lane),flip*(2.16+1.2*age),.48+1.17*lane);
    let wash=mix(root,screen,u);
    let color=mix(vec3f(.017,.44,1.74),vec3f(1.61,.071,.012),smoothstep(.54,.87,m.memory));
    let core=mix(color,vec3f(.79,1.11,1.56),.59*offset);
    let glowLine=select(2.81,.067,(id/2u)%4u!=0u);
    let ink=core*glowLine*energy*(1.-.58*u);
    return glow(select(wash,beam,upper),ink,m);
}
fn spangle(id:u32,a:u32,m:Music)->Trace {
    let b=id/96u;
    let j=id%96u;
    let high=j>47u;
    let note=select(stage.music[m.deck].melody[b],stage.music[m.deck].air[b],high);
    let age=note.x;
    let h=seed(id);
    let r=seed(733u+id);
    let k=f32(b);
    let life=note.y*smoothstep(.26,.89,note.y)*exp(-max(.0,age-.046)*select(4.1,7.1,high));
    if life<.013 {return blank();}
    let u=f32(a)/512.-.5;
    let prog=1.-exp(-4.87*age);
    let spread=constellationSize(m);
    let origin=comet(m,age,k,spread);
    let previous=history(m.deck,.071*k+age);
    let mark=vec3f((k-3.5)*.825+.43*previous.x,.21+.48*previous.y,.49+previous.z);
    let head=mix(mark,origin,showtime(m));
    let radius=.41+note.z*.88;
    let phi=TAU*note.z+1.43*k+select(.0,1.41,high);
    let star=turn(vec2f(radius+prog*.7,.0),phi);
    let pop=vec3f(star,.046+.53*prog);
    let angle=PI*f32(j%4u)*.25+.043+.13*note.z;
    let beam=1.-abs(2.*u);
    let span=(1.-.71*prog)*(.72+.66*h)*select(.62,1.16,j%2u==1u);
    let ray=turn(vec2f(u*span,.039*(h-.5)*beam*beam),angle);
    let flare=head+pop+vec3f(ray,.0);
    let dust=vec3f(turn(vec2f(age*(1.7+h)+.37+.096*u,.013*u),r*TAU),.67*(h-.5));
    let accent=j%48u<16u;
    let p=select(head+dust,flare,accent);
    let strength=select(.61*beam,.54*pow(beam,6.)+.026,accent);
    let iridescent=mix(prism(fract(.29*h+.36*k)),vec3f(1.31,1.12,.61),.53*h);
    return glow(p,iridescent*strength*life,m);
}
fn stepEcho(id:u32,a:u32,m:Music)->Trace {
    let s=select(-1.,1.,id>=384u);
    var echo=.0;
    let side=select(0u,1u,s>.0);
    for (var b=side;b<8u;b+=2u) {
        let note=stage.music[m.deck].body[b];
        let voice=smoothstep(.84,1.17,note.y);
        echo=max(echo,voice*smoothstep(.0,.037,note.x)*exp(-5.74*max(.0,note.x-.08)));
    }
    let life=echo*m.score.y*(1.-smoothstep(.73,2.43,m.activity.w));
    if life<.014 {return blank();}
    let u=f32(a)/512.;
    let j=id%384u;
    let beat=stage.decks[m.deck].clock.y;
    let actor=dancer(j*2u,u,.0,m,beat-.88+.36*s);
    let pos=actor.p;
    let dust=seed(a*97u+id)-.5;
    let x=pos.x+1.78*s+.17*s*(1.-life);
    let arm=vec3f(x,pos.y-.021,pos.z-.71);
    let r=seed(id);
    let split=.044*(1.-life)+.09*pow(r,8.);
    let ghost=arm+vec3f(split*dust,.016*dust,.038*r);
    let tint=select(vec3f(.023,.79,1.25),vec3f(1.29,.15,.034),s>.0);
    let gain=.032+.076*r+.49*pow(max(.0,dust+.5),4.);
    return glow(ghost,tint*life*gain*(.31+.69*sin(PI*u)),m);
}
fn mist(id:u32,a:u32,m:Music)->Trace {
    let slot=(id/48u)%8u;
    let air=stage.music[m.deck].air[slot];
    let flash=hammer(air,.0);
    let h=seed(id+703u);
    let r=seed(id+81u);
    let u=f32(a)/512.;
    let s=select(-1.,1.,id%2u==1u);
    let t=m.flow;
    let lane=select(.0,1.,id>383u);
    let speed=.29+.54*h;
    let distance=fract(9.3*r-.086*t);
    let x=s*(.91+5.14*seed(id+41u));
    let z=.97-distance*7.69;
    let y=-1.27+5.*fract(h*37.-speed*t);
    let rain=vec3f(x+.029*u,y+u*(.073+.19*h+.27*flash),z);
    let edge=exp(-6.9*air.x)*air.y;
    let skyline=vec3f(s*(2.72+.51*h),-1.21+.009*seed(id*31u),1.89-18.*distance+u*(1.13+.98*edge));
    let ink=mix(vec3f(.043,.51,1.21),vec3f(1.29,.03,.18),step(.0,s));
    let intensity=mix(.016+.19*flash,.023+.31*edge,lane)*sin(PI*u);
    return glow(mix(rain,skyline,lane),ink*intensity*(.17+.91*h),m);
}
fn slipstream(id:u32,a:u32,m:Music)->Trace{
    let b=id/96u;
    let s=select(-1.,1.,id%2u==0u);
    let solo=1.-murmur(m);
    let u=f32(a)/512.;
    let j=id%96u;
    let k=f32(b);
    let note=stage.music[m.deck].melody[j/12u];
    let h=seed(id+43u);
    let r=seed(id+81u);
    let t=m.flow;
    let main=select(.17,1.,b==0u);
    let tail=vec3f(-1.36,.28*s,.15*sin(2.21*t+.62*k));
    let origin=flightPoint(b,tail,m);
    let strength=max(.0,note.y)*smoothstep(.02,.14,note.x)*exp(-2.6*max(0.,note.x-note.w));
    let stroke=pow(max(0.,1.-abs(u-.78*note.x)),17.)*strength;
    let rest=1.-u;
    let angle=3.74*u-.57*t+.38*k+TAU*r;
    let fan=(.06+.09*u)*(.18+1.83*pow(h,4.));
    let wind=vec3f(-2.61-.85*h-.63*solo,s*.37+.37*sin(u*7.9-.73*t+1.6*k),.35*cos(u*6.3-.48*t+1.2*k));
    let ink=vec3f(.43*sin(angle),cos(angle),sin(angle))*fan*(.41+1.73*stroke);
    let path=origin+u*(wind+ink);
    let scatter=pow(seed(9203u*id+a),22.);
    let fire=mix(vec3f(1.39,.16,.008),vec3f(1.61,.97,.26),r);
    let power=(.007+.17*stroke)*(.36+.81*h)+scatter*(.048+2.6*stroke)*h;
    return glow(path,fire*power*rest*(.83+.75*stroke)*mix(.63,main,solo),m);
}
fn peal(id:u32,a:u32,m:Music)->Trace{
    let b=id/192u;
    let j=id%192u;
    let n=select(stage.music[m.deck].melody[b],stage.music[m.deck].air[b],j>131u);
    let h=seed(417u+id);
    let life=n.y*smoothstep(.28,.66,n.y)*smoothstep(.0,.039,n.x)*(1.-smoothstep(.16,.76,n.x));
    if life<.011 {return blank();}
    let c=resonator(b,m);
    let u=f32(a)/512.;
    let ring=sin(PI*u);
    let age=n.x;
    let phi=TAU*h+.26*age;
    let k=seed(157u+id);
    let color=mix(vec3f(.074,.71,1.32),vec3f(1.74,.72,.093),k);
    if j<81u {
        let sweep=clamp(age*(1.39+.84*k)-.21*(1.-u),.0,1.);
        let peer=(b+select(1u,7u,k<.5))%8u;
        let end=resonator(peer,m);
        let tether=mix(c.xyz,end.xyz,sweep)+vec3f(.02*(h-.5),(.59+.5*n.z)*sin(PI*sweep),.2*sin(phi)*sweep);
        return glow(tether,color*life*u*(.003+.089*pow(h,4.)),m);
    }
    let r=(.16+age*(.85+1.59*k))*(.49+h*.71);
    let q=turn(vec2f(r*(.81+.18*u),.052*u*u),phi);
    let offset=vec3f(q.x,-.046+q.y+.87*age-2.26*age*age,age*(2.*k-1.));
    let point=c.xyz+offset+vec3f(.015*cos(u*6.),.019*sin(u*6.),0.);
    let ink=color*ring*life*(.012+.26*pow(k,4.));
    return glow(point,ink,m);
}
fn spume(id:u32,a:u32,m:Music)->Trace {
    let k=id/8u;
    let lead=(k/6u)%8u;
    let hi=(id%8u)<4u;
    let n=select(stage.music[m.deck].body[lead],stage.music[m.deck].air[lead],hi);
    let t=n.x;
    let weight=n.y*exp(-max(.0,t-.22)*6.5)*smoothstep(.0,.051,t);
    if weight<.02 {return blank();}
    let s=select(-1.,1.,seed(k+17u)>.53);
    let q=seed(31u+k);
    let b=u32(seed(k+53u)*2.57);
    let tip=.62+seed(k+13u)*.31;
    let crest=breaker(b,s,q,tip,m,t);
    let ink=mix(vec3f(1.54,.37,.017),vec3f(1.27,1.1,.74),seed(id+119u));
    let h=seed(id);
    let u=f32(a)/512.;
    let dt=max(.0,t-.13*(1.-u));
    let vx=-s*(1.24+.88*h+1.21*n.z);
    let vy=1.42+2.31*q+1.16*n.y;
    let arc=vec3f(vx,vy,1.81*sin(h*TAU))*dt-vec3f(0.,5.61*dt*dt,0.);
    let branch=vec3f(.6*sin(11.*u+h),cos(6.*u),sin(u*TAU))*.029;
    let drop=vec3f(cos(7.*u),sin(7.*u),.0)*(.003+.019*h);
    let point=crest.xyz+arc+mix(branch,drop,h);
    return glow(point,ink*weight*(.004+.089*pow(h,5.))*u*storm(m),m);
}
fn fallingGold(id:u32,a:u32,m:Music)->Trace{
    let lead=(id/83u)%8u;
    let hi=(id%2u)==0u;
    let hit=select(stage.music[m.deck].melody[lead],stage.music[m.deck].air[lead],hi);
    let phase=hit.x;
    let sustain=select(hit.w,.06,hi);
    let life=hit.y*smoothstep(.0,.07,phase)*(1.-smoothstep(.27,1.3,phase-sustain));
    if life<.02 {return blank();}
    let u=f32(a)/512.;
    let key=seed(17u+id);
    let row=seed(id+147u);
    let angle=key*TAU+.92*phase;
    let r=.12+(.27+.73*row)*phase*1.78;
    let ring=turn(vec2f(r,0.),angle);
    let p=vec3f((hit.z-.5)*3.1+ring.x,ring.y+.36*phase+.36*key-.31,
        1.21-1.63*phase-1.17*row);
    let dotTrail=turn(vec2f(.014*(.24+key),.0),u*TAU*4.);
    let point=p+vec3f(dotTrail-.058*u*ring,.017*sin(PI*u));
    let foil=mix(vec3f(1.51,.27,.013),vec3f(1.16,.95,.39),key);
    return glow(point,foil*(.002+.036*pow(key,8.))*life*(1.-u),m);
}
// Split the strokes of the line just sung into seeds in front of the scene.
// Their positions come from the same glyph atlas that draws the words.
fn residue(id:u32,a:u32,m:Music)->Trace {
    let p=i32((id*163u)%1792u);
    let ix=vec2f(255.,65280.);
    let x=dot(textureLoad(lettering,vec2i(p,384),i32(m.deck),0).rg,ix);
    let y=dot(textureLoad(lettering,vec2i(p,385),i32(m.deck),0).rg,ix);
    let at=vec2i(round(vec2f(x,y)));
    let sample=textureLoad(lettering,at,i32(m.deck),0).rg;
    let k=min(127u,u32(round(sample.g*255.)));
    let time=stage.lyrics[m.deck].glyphs[k];
    let age=m.words.x-time.y;
    let end=m.words.x-m.words.y;
    if age<.0 || sample.x<.03 {return blank();}
    let s=seed(7u*id+31u);
    let f=seed(11u*id);
    let offset=(vec2f(x,y)/vec2f(1792.,384.)-.5)*vec2f(1.,-1.);
    let printed=turn(offset*paperSize(m),typeTilt(m))+paperCentre(m);
    let base=printed+vec2f(0.,textCurve(m,printed.x));
    let u=f32(a)/512.;
    let burst=smoothstep(.0,1.38,end+.087);
    let impulse=1.-exp(-3.21*max(.0,end));
    let change=m.arc.z*1.18;
    let past=history(m.deck,.93*s);
    let vortex=(.37+f)*impulse+.21*burst;
    let flicker=smoothstep(.0,.12,age)*exp(-7.*max(.0,age-.047));
    let drive=.53*impulse+.21*burst+.03*flicker;
    let chord=vec2f(m.bow.x-past.x,m.bow.y-past.y);
    let wing=turn(base,sign(base.x)*vortex*(.42+1.3*s));
    let reach=wing*(1.+.53*impulse+.62*change*burst);
    let drift=drive*vec2f(.67*(f-.5)+.24*chord.x,.09+.36*s+.41*chord.y);
    let span=abs(base.x);
    let side=sign(base.x);
    let arcage=max(0.,end-(.047+.23*s)*u);
    let lift=1.-exp(-5.37*arcage);
    let opening=vec2f(side*(.06+.75*span+.061*f),.43*span+.28*base.y);
    let closing=vec2f(side*(.11+.7*span),-.13-.46*span-.27*base.y);
    let fold=select(closing,opening,base.y>.0);
    let pennant=mix(base,fold,lift)+lift*vec2f(.063*(s-.5),.11*(s-.5)+.079*chord.y);
    let wind=turn(pennant,side*(.39+.62*f)*lift+.043*sin(6.1*lift+11.*s)*lift);
    let xy=mix(reach+drift,wind*(1.+.55*burst),garden(m));
    let z=2.29+.73*drive*(2.*s-1.);
    let r=.00054+.002*pow(s,7.);
    let arc=turn(vec2f(r,0.),u*TAU*3.4);
    let tail=turn(vec2f(.0,.008+.083*impulse),.21+.41*side+1.72*(s-.5));
    let trail=tail*drive*u*(1.-.86*garden(m));
    let loc=vec3f((xy+arc-trail)*(4.35-z)/1.135,z-.14*drive*u);
    let dye=mix(vec3f(.13,.63,1.46),vec3f(1.72,.69,.19),f);
    let rise=flicker*.21+smoothstep(-.024,.106,end);
    let light=(.002+.037*pow(f,4.))*rise*(1.-smoothstep(.24,1.34,end));
    let dustLight=1.+.59*change+1.31*impulse;
    return Trace(screen(loc),dye*light*(1.-u)*sample.r*dustLight);
}

// A bowed trace is carried through the same space as the plants. The upper
// partials part from it as the note bends, the old stroke stays on its path.
fn bowhair(id:u32,a:u32,m:Music)->Trace {
    let u=f32(a)/512.;
    let row=f32(id%96u)/95.-.5;
    let group=f32(id/96u);
    let seedling=seed(27u*id);
    let lane=4u+(id/96u)%8u;
    let travel=u*(.29+2.14*u);
    let p=history(m.deck,travel);
    let held=history(m.deck,travel+.063);
    let amount=band(m.deck,lane,u*1.15);
    let singing=clamp(44.*(p.w-held.w),.0,1.);
    let dawn=1.-smoothstep(.37,1.34,m.bow.w);
    let dusk=1.-smoothstep(6.,19.,m.story.y);
    let solo=max(max(dawn,dusk),m.written*(1.-smoothstep(.0,.53,m.lens.y)));
    let angle=TAU*(.237*group+.087*m.cue.x*u)+3.*p.y+3.94*row+.81*p.x+.75*singing;
    let r=(.017+.096*group+.61*amount+.25*singing)*sin(PI*u)+.062*abs(row);
    let hair=turn(vec2f(r,.07*row),angle);
    let tip=vec3f(1.65*p.x,1.42*p.y,.39*p.z);
    let body=tip+vec3f(.67-2.29*u+.21*hair.x,.22*u-.57*u*u+hair.x,.61+hair.y);
    let root=stem(0u,m);
    let scroll=mix(root,body,smoothstep(.0,.62,u));
    let point=mix(scroll,body-vec3f(.59,0.,0.),solo);
    let ray=seed(a+1881u*id)-.5;
    let split=(.027+.173*u)*pow(seedling,5.)*ray;
    let pos=point+vec3f(.17*split,split,.083*row);
    let gold=vec3f(1.7,.59,.118);
    let cyan=vec3f(.19,.77,1.37);
    let hue=mix(cyan,gold,.51+.48*cos(1.18*group+.23*m.cue.y+.74*p.y));
    let grain=pow(abs(2.*ray),29.);
    let glint=pow(.5+.5*cos(5.4*angle+3.*row),12.);
    let light=(.43+1.55*amount+.89*singing)*(.002+.026*glint+.012*seedling*seedling+.093*grain);
    let life=(1.-smoothstep(.38,1.,u))*smoothstep(.0,.0021,p.w);
    return glow(pos,hue*light*life*(.081+.93*solo+.22*m.tone.z),m);
}
@vertex fn strand(@builtin(vertex_index) a:u32,@builtin(instance_index) instance:u32)->Trace{
    let id=instance%1536u;
    let m=music(instance/1536u);
    if m.words.z>.0 && (id>=768u || m.words.x>m.words.y) {return residue(id,a,m);}
    if seed(37u*id+1u)>m.lens.y && !(garden(m)>.71 && id>=768u) {return blank();}
    if fault(m)>.72 {
        if id<512u && fast(m)>.51 {return cinder(id,a,m);}
        if id<768u && fast(m)<.42 {return sparksOff(id,a,m);}
        return blank();
    }
    if vault(m)>.72 {
        if id<768u {return rafters(id,a,m);}
        return blank();
    }
    if groove(m)>.72 {
        if id<768u {return spangle(id,a,m);}
        return blank();
    }
    if street(m)>.71 {
        if id<480u {return mist(id,a,m);}
        if id<1248u && m.score.y>.17 {return stepEcho(id-480u,a,m);}
        return blank();
    }
    if ocean(m)>.045 && m.score.x+m.score.w>.65 && id<1280u {return stardust(id,a,m);}
    if chimes(m)*m.score.z>.42 {return peal(id,a,m);}
    if garden(m)>.71 {
        if id>=768u && id<1152u && m.score.z<.26 {return bowhair(id-768u,a,m);}
        if id<768u && m.score.z<.42 {return pollen(id,a,m);}
        return blank();
    }
    if wings(m)*(m.score.x+m.score.z)>.64 {
        if id<768u {return slipstream(id,a,m);}
        if id>=1024u && id<1280u {return flourish(id,a,m);}
        return blank();
    }
    if storm(m)>.38 {return spume(id,a,m);}
    if duet(m)>.51 && m.score.z<.45 {return fallingGold(id,a,m);}
    if cut(m)>.71 && street(m)<.44 {
        if id<60u && conductor(m)>.28 {return tendons(id,a,m);}
        if id>=768u && id<1024u && id%5u==0u && unspoken(m)<.28 && m.score.z<.38 {return flourish(id,a,m);}
        return blank();
    }
    if id>=768u {
        if id%2u!=0u {return blank();}
        return flourish(id,a,m);
    }
    if id<60u && conductor(m)>.28 {return tendons(id,a,m);}
    if garden(m)>.53 && id%3u!=0u {return pollen(id,a,m);}
    if m.score.w>.08 && seed(id+221u)<m.score.w*(1.-lyric(m))*(1.-.87*silver(m)) {return frond(id,a,m);}
    if id%2u!=0u {return blank();}
    if lyric(m)*(m.score.x+m.score.w)*(1.-garden(m))>.35 {
        if id<384u {return breath(id,a,m);}
        return lanterns(id,a,m);
    }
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
    let strike=chimes(m)*m.score.z;
    let ring=vec2f(.32-.73*m.mark.x,.036+.16*m.arc.w+.084*strike);
    let shift=turn(vec2f(p.x/m.lens.x,1.14),-stage.view.z-m.yaw);
    let x=shift.x;
    let horizon=-.221;
    let water=max(0.,horizon-p.y);
    let y=p.y+water*2.;
    let ripple=dust(vec2f(floor(p.y*stage.view.y),31.));
    let wavet=ripples(vec2f(x,water),t);
    let q=vec2f(x+water*(ripple-.5)*1.22,y+water*(.47*(ripple-.5)+.39*wavet.y));
    let r=.12+.076*m.arc.x+.028*cos(.067*t)+.057*murmur(m);
    let d=length(q-ring);
    let eclipse=ring-vec2f(r*.51+.059*cos(.084*t),.042)*(1.-.96*strike)*(1.-.63*m.arc.y);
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
    let night=vec3f(.019,.026,.093)*fog+vec3f(.062,.016,.18)*exp(-3.8*d);
    let tear=exp(-abs(d-r)*62.)*sun;
    let point=pow(dust(floor(q*394.)),348.);
    field=mix(field,night+tear*1.77+.17*point,strike);
    field=mix(field,sun*(1.+.23*m.power.y),1.-smoothstep(r-.001,r+.001,d));
    let veil=(1.-smoothstep(r-.002,r+.002,l))*(1.-smoothstep(r-.0009,r+.001,d));
    field=mix(field,.005+.082*zenith+.04*hot*air,veil*.992);
    field+=sun*(.067+bridge(m)*.18+1.24*strike)*exp(-abs(d-r)*470.);
    field+=sun*(.057+.41*strike)*exp(-abs(d-r)*9.7);
    let angle=atan2(q.x-ring.x,q.y-ring.y);
    let rays=cloud(vec2f(sin(angle)*43.,cos(angle)*43.)+.056*m.flow);
    let light=exp(-13.5*max(.0,d-r))*(.036+.14*pow(rays,4.));
    field+=sun*light*smoothstep(r-.002,r+.002,d);
    let cloudline=cloud(q*vec2f(5.,27.)+clouds-.016*t);
    let gild=smoothstep(.65,.84,cloudline)*exp(-6.*abs(y-.04));
    field=mix(field,vec3f(.27,.031,.012)+.07*sun,gild*(.5-.43*strike));
    let z1=x+.018*sin(.047*t);
    let z2=x-.039*sin(.049*t);
    let ridge=pow(abs(x-.02),1.27)*.31;
    let peak0=cloud(vec2f(2.*z1,2.2))*.105+cloud(vec2f(11.*z1,5.))*.027+cloud(vec2f(42.*z1,1.21))*.012;
    let peak1=cloud(vec2f(3.*z2,7.8))*.12+cloud(vec2f(15.*z2,9.))*.032+cloud(vec2f(57.*z2,.2))*.008;
    let peak2=cloud(vec2f(6.*x,.4))*.081+cloud(vec2f(38.*x,1.13))*.022;
    let mist=exp(-24.*abs(y-horizon))*(1.-strike);
    let gold=vec3f(.24,.146,.064);
    let far=1.-smoothstep(horizon+peak0+ridge-.026,horizon+peak0+ridge-.021,y);
    let middle=1.-smoothstep(horizon+peak1+.51*ridge-.054,horizon+peak1+.51*ridge-.049,y);
    let front=1.-smoothstep(horizon+peak2+.29*ridge-.071,horizon+peak2+.29*ridge-.066,y);
    field=mix(field,vec3f(.147,.049,.024)+gold*mist,far);
    field=mix(field,vec3f(.041,.011,.022)+.56*gold*mist,middle);
    field=mix(field,vec3f(.006,.005,.014)+.054*gold*mist,front);
    field+=vec3f(.97,.26,.046)*.11*exp(-abs(y-horizon)*32.);
    if water>0. {
        let z=.24/(water+.002);
        let stripe=cloud(vec2f(20.*q.x+z*p.x,93.*water+.08*t))*.44+.56*ripple;
        let spot=1.-smoothstep(0.,.26,abs(ring.x-q.x));
        let kick=pulse(m,min(.6,water*.73));
        field*=.035+.42*stripe*stripe;
        field+=mix(azur,sun,spot)*(.11+spot*1.44+kick.y*.79)*pow(stripe,8.);
    }
    return field;
}

fn hall(p:vec2f,m:Music)->vec3f{
    let xz=turn(vec2f(p.x/m.lens.x,1.14),-stage.view.z-m.yaw);
    let q=vec2f(xz.x,p.y);
    let h=length(q);
    let light=metal(m);
    let warm=flame(m);
    let dist=length(vec2f(q.x*1.5,q.y-.1));
    let lit=clamp(.08+.7*m.arc.z+.29*bridge(m),0.,1.);
    let beat=pulse(m,.076*dist);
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

fn noise4(n:vec4u)->vec4f {
    let a=n*1664525u+1013904223u;
    let b=(a^(a>>vec4u(16u)))*2246822519u;
    return vec4f(b^(b>>vec4u(13u)))/4294967296.;
}
fn vapour(p:vec3f)->f32 {
    let cell=floor(p);
    let f=fract(p);
    let u=f*f*(3.-2.*f);
    let id=vec4u(bitcast<u32>(i32(dot(cell,vec3f(1.,127.,113.)))))+vec4u(0u,127u,113u,240u);
    let corners=mix(noise4(id),noise4(id+1u),u.x);
    return mix(mix(corners.x,corners.y,u.y),mix(corners.z,corners.w,u.y),u.z);
}
fn cloudBank(p:vec3f,opening:f32)->f32{
    let axle=abs(p.x-.37*sin(.61*p.z));
    let base=.68+1.47*smoothstep(.23,4.21,axle);
    let bank=.54*abs(p.y-base)+.13*max(0.,p.z-7.);
    let inside=.67*smoothstep(.01,2.95,axle+.37)-.31-bank;
    let q=p*vec3f(1.25,.84,1.25);
    return inside+1.21*(vapour(q*.76)-.5)+.55*(vapour(q*1.64+4.93)-.5)-.23*opening;
}
fn weather(ray:vec3f,m:Music,light:vec3f)->vec4f{
    let sun=normalize(light);
    let opening=ocean(m);
    let drift=vec3f(.014,.0007,-.002)*m.flow;
    let ink=mix(vec3f(.018,.011,.03),vec3f(.003,.013,.036),opening);
    let sky=mix(vec3f(.14,.033,.037),vec3f(.015,.061,.116),opening);
    let lightEdge=mix(vec3f(1.51,.39,.094),vec3f(.083,.35,.46),opening);
    let pearl=mix(vec3f(1.51,.9,.41),vec3f(.51,.96,1.37),opening);
    var stack=vec4f(0.);
    let shift=.5+.06*(dust(floor(ray.xy*stage.view.y))-.5);
    let steps=select(39u,25u,stage.decks[1u-m.deck].mixer.x>.0);
    let interval=8.415/f32(steps);
    for(var j=0u;j<steps;j++){
        let d=2.48+(shift+f32(j))*interval;
        let pos=ray*d;
        let p=pos+vec3f(sin(drift.x)*.53,.0,.0);
        let q=pos+drift;
        let h=cloudBank(p,opening);
        if h>-.26 {
            let fine=.39*(vapour(3.51*q)-.5)+.181*(vapour(7.12*q+11.)-.5)+.082*(vapour(14.83*q)-.5);
            let density=max(.0,h+fine);
            if density<.0001 {continue;}
            let opacity=1.-exp(-10.59*interval*density);
            let near=max(.0,cloudBank(p+sun*.26,opening));
            let far=max(.0,cloudBank(p+sun*.84,opening));
            let gradient=clamp(3.2*(density-near)+.36,.03,1.);
            let backlight=exp(-3.17*near-2.17*far);
            let soft=backlight*(.39+.61*gradient);
            let edge=exp(-5.41*density)*gradient*backlight;
            let rim=exp(-9.*abs(density-near-.117))*backlight;
            let color=ink+sky*soft+lightEdge*(.34*soft+.61*edge)+.43*pearl*rim;
            stack+=(1.-stack.w)*vec4f(color,1.)*opacity;
        }
        if stack.w>.994 {break;}
    }
    return stack;
}

fn choir(p:vec2f,m:Music)->vec3f{
    let t=m.flow*.083;
    let mv=turn(vec2f(p.x/m.lens.x,1.14),-stage.view.z-m.yaw);
    let sea=max(0.,-.234-p.y);
    let wave=ripples(vec2f(mv.x,sea),m.flow);
    let spec=clamp(.34+.13*dust(vec2f(floor(p.y*stage.view.y),8.))+.92*wave.y+.28*wave.x,0.,1.);
    let x=mv.x+sea*(spec-.5)*.68;
    let y=(p.y+sea*(2.+wave.y)+.234)/m.lens.x-.234;
    let q=vec2f(x,y);
    let night=ocean(m);
    let light=vec2f(.087*sin(.43*t)+.34*night,-.101+.36*night);
    let d=length(q-light);
    let sun=mix(vec3f(1.58,.44,.063),vec3f(.17,.72,.99),night);
    let white=mix(vec3f(1.68,.93,.44),vec3f(.66,1.12,1.36),night);
    let ray=normalize(vec3f(q+vec2f(0.,.222),1.134));
    let air=weather(ray,m,vec3f(-mv.x*2.9,1.24,.71));
    let twilight=4.*night*(1.-night);
    let dusk=mix(vec3f(.39,.082,.016),vec3f(.012,.058,.096),night);
    let vanishing=mix(dusk,vec3f(.17,.014,.17),.82*twilight);
    let zenith=mix(vec3f(.024,.003,.051),vec3f(.0003,.0019,.017),night);
    let star=pow(dust(floor(q*430.)),482.);
    let sky=mix(vanishing,zenith,smoothstep(-.23,.35,y));
    let glow=sun*(.32-.27*night)*exp(-4.1*d);
    let halo=white*(.16+.86*(1.-night))*exp(-12.*d);
    let band=cloud(q*vec2f(5.,12.)+.092*t);
    let arc=pow(max(0.,1.-abs(y-.04-.13*sin(x*3.4-1.14*t))),6.);
    let path=sun*.067*arc*band;
    let rimSize=.051-.012*night;
    let orb=1.-smoothstep(rimSize,rimSize+.0016,d);
    let fire=mix(vec3f(1.41,.67,.057),vec3f(1.14,1.47,1.67),night);
    var disc=fire;
    if orb>.0 && night>.0 {
        let lunar=(q-light)/rimSize;
        let sphere=vec3f(lunar,sqrt(max(.0,1.-dot(lunar,lunar))));
        let shade=smoothstep(-.31,.69,dot(sphere,vec3f(-.43,.29,.82)));
        let ash=.48*vapour(3.6*sphere)+.23*vapour(9.4*sphere)+.13*vapour(19.*sphere);
        let mare=smoothstep(.41,.65,ash);
        disc*=mix(1.,(.18+.77*shade)*(.7+.13*ash-.47*mare),night);
    }
    let atmosphere=sky+glow+halo+white*star*night+path+orb*disc;
    let bow=history(m.deck,abs(x)*.88);
    let rift=.235+.083*bow.y+.133*sin(4.9*x+.69*t)+.066*cos(9.81*x-.42*t);
    let curtains=cloud(vec2f(17.*x+2.*y+.67*t,21.88))+.21*cloud(vec2f(151.*x+16.*y+.31*t,1.13));
    let height=y-rift;
    let rays=exp(-abs(height)*mix(11.,3.,smoothstep(.0,.07,height)));
    let ribbon=pow(max(.0,curtains),2.87)*rays+.31*exp(-abs(height)*52.);
    let aurora=mix(vec3f(.01,.36,.47),vec3f(.23,.037,.45),smoothstep(.11,.34,y));
    let auroral=aurora*ribbon*night*(.34+.84*bridge(m));
    let blush=mix(vec3f(1.),vec3f(.87,.36,.93),twilight);
    let lightField=(atmosphere+auroral)*(1.-air.w)+air.xyz*(1.-.79*night)*blush;
    let at=atan2(x-light.x,y-light.y);
    let shine=pow(.5+.5*sin(at*37.+4.51*band),7.)*.37;
    let gas=exp(-d*4.6)*(.3+.7*shine)*(.37+.42*band)*(.47+.48*bridge(m));
    let flare=white*(.019+.093*gas)*exp(-abs(x-light.x)*17.);
    let line=.54*exp(-abs(y+.234)*53.);
    let color=lightField+flare+sun*(gas*.29+line);
    let glint=pow(max(.0,spec),7.)*(1.+5.41*exp(-abs(x-light.x)*8.));
    let column=exp(-12.*abs(x-light.x+wave.x*sea));
    let shade=vec3f(.001,.004,.013)+.058*sun*column;
    let water=color*(.014+.46*spec*spec)+white*glint*(.067+.9*column)+shade;
    return select(color,water,sea>.0);
}

fn seaTouch(p:vec2f,m:Music,ripple:vec2f)->vec3f{
    let end=centre(leviathan(128u,1.,.0,m,m.deck).p,m);
    let start=centre(leviathan(128u,.02,.0,m,m.deck).p,m);
    let tip=end.xy*1.135/(4.35-end.z);
    let base=start.xy*1.135/(4.35-start.z);
    let contact=smoothstep(.17,.31,-tip.y);
    let mixPoint=clamp((base.y+.234)/max(.01,base.y-tip.y),.0,1.);
    let center=mix(base,tip,mixPoint);
    let delta=vec2f(p.x-center.x,(-.234-p.y)*4.7-.07);
    let radius=length(delta)+.017*ripple.x;
    let age=.76*m.flow;
    let ring=cos(138.*radius-13.*age+1.26*ripple.y);
    let rippleGlow=pow(max(.0,ring),8.)*exp(-7.8*radius);
    let light=vec3f(.17,.74,.91)*(.51+rippleGlow)*exp(-13.2*radius);
    let white=vec3f(.65,1.13,1.45)*rippleGlow;
    return (light+white)*contact*(.63+.86*ripple.y);
}
// The type and the geometry share one projection and the same clock.
fn paperSize(m:Music)->vec2f {
    let aspect=stage.view.x/stage.view.y;
    let soft=m.words.w==1.;
    let wide=select(select(1.43,1.18,m.words.w==2.),select(1.22,.92,m.form==SEA),soft);
    let width=min(aspect*.924,mix(wide,1.04,cut(m)));
    return vec2f(width,width*384./1792.);
}
fn paperCentre(m:Music)->vec2f {
    let soft=f32(m.words.w==1.);
    let y=mix(mix(select(-.211,-.132,m.words.w==3.),.016,soft),-.106-.032*m.score.z,cut(m));
    if m.form==SEA {return vec2f(.0,.12-.12*ocean(m)+.024*m.bow.y);}
    let offset=history(m.deck,.16).xy;
    return vec2f(.027*offset.x,y+.024*offset.y);
}
fn textCurve(m:Music,x:f32)->f32 {
    return cut(m)*x*x*mix(.52,.65,m.score.z);
}
fn typeTilt(m:Music)->f32 {
    if m.words.w==2. {return .054;}
    if m.words.w==3. {return -.035*m.mark.y;}
    return .0;
}
fn recital(m:Music,point:vec2f,picture:vec3f)->vec3f {
    let clock=m.words;
    let age=clock.x;
    let elapsed=max(.0,age-clock.y);
    let enter=smoothstep(.0,.086,age);
    let leave=1.-smoothstep(.0,.24,elapsed);
    let screen=enter*leave;
    let voice=clamp(.31*m.tone.w+.27*m.tone.z,.0,1.);
    let crop=paperSize(m);
    let relative=turn(point-paperCentre(m)-vec2f(0.,textCurve(m,point.x)),-typeTilt(m))/crop;
    let fade=exp(-1.43*relative.y*relative.y);
    let soft=f32(clock.w==1.);
    let print=clock.w>=2.;
    let veil=select(select(.42+.58*fade,.15+.68*fade,m.form==SEA),.89*fade,print);
    let background=picture*mix(1.,mix(.32,.048,soft),screen*veil);
    let texel=relative*vec2f(1.,-1.)+.5;
    if any(texel<vec2f(0.)) || any(texel>=vec2f(1.)) {return background;}
    let at=vec2i(texel*vec2f(1792.,384.));
    let data=textureLoad(lettering,at,i32(m.deck),0).rg;
    let glyph=u32(round(255.*data.y));
    let word=stage.lyrics[m.deck].glyphs[min(glyph,127u)];
    let wordAge=age-word.y;
    let ink=smoothstep(-.027,.04,wordAge);
    let accent=exp(-6.*max(.0,wordAge-.046));
    let old=smoothstep(.0,.23,age-word.z);
    let cream=vec3f(1.,.921,.716);
    let foil=mix(vec3f(.93,.99,1.),cream,soft);
    let aurora=mix(vec3f(.13,.96,1.28),vec3f(1.38,.49,.113),soft);
    var color=mix(foil,aurora,accent*(.41+.33*voice))*(1.-.23*old);
    var base=background;
    if print {
        let pop=clock.w==2.;
        let stepInk=select(vec2i(-2,3),vec2i(2,-3),pop);
        // Colour the cut edges in four register layers. Each layer is
        // uncovered by the same word as the face that casts it.
        for(var j=5;j>0;j--){
            let stamp=at+j*stepInk;
            if any(stamp<vec2i(0)) || any(stamp>=vec2i(1792,384)) {continue;}
            let tap=textureLoad(lettering,stamp,i32(m.deck),0).rg;
            let idx=min(127u,u32(round(tap.g*255.)));
            let onset=stage.lyrics[m.deck].glyphs[idx].y;
            let mask=tap.r*smoothstep(.0,.06,age-onset);
            let shadow=mix(vec3f(.96,.023,.006),vec3f(.043,.003,.19),f32(j)*.2);
            let edge=mix(vec3f(.076,.023,.064),vec3f(1.,.37,.045),f32(j)*.16);
            base=mix(base,select(shadow,edge,pop),mask*screen);
        }
        let ripe=vec3f(1.,.38,.016);
        let flash=select(vec3f(1.,.04,.037),ripe,pop);
        let paper=select(vec3f(.94,.97,1.),vec3f(1.,.95,.77),pop);
        let key=exp(-3.8*max(.0,wordAge-.047));
        color=mix(paper,flash,key*(.84+.11*voice))*(1.-.14*old);
    }
    return mix(base,color,data.x*ink*screen);
}
fn performance(point:vec2f,deck:u32)->vec3f{
    let m=music(deck);
    let f=m.score;
    let size=stage.view.xy;
    let uv=vec2f(point.x*size.y/size.x,-point.y)+.5;
    let px=1./size;
    var field=vec3f(.001,.0011,.0024);
    let flight=wings(m);
    let air=f.x*flight+f.z*flight*(.32+.1*chimes(m));
    if air>.001 {field+=sky(point,m)*air;}
    let still=(f.x*(1.-flight)+f.w*lyric(m))*(1.-garden(m))*(1.-groove(m))*(1.-vault(m));
    if garden(m)>.001 {
        let q=point/m.lens.x+vec2f(.34*m.yaw,0.);
        let t=m.flow;
        let v=.061+.78*cloud(q*vec2f(3.,4.)+t*.027)+.21*cloud(q*16.-t*.041);
        let sun=vec2f(.36+.26*cos(.06*t),.47);
        let d=length(q-sun);
        let theta=atan2(q.x-sun.x,sun.y-q.y);
        let leaves=cloud(vec2f(theta*5.,.13*t))+.34*cloud(vec2f(theta*21.,.071*t));
        let sunlit=pow(max(.0,leaves),2.)*exp(-3.76*d);
        let wash=vec3f(.97,.51,.21);
        let shadow=vec3f(.003,.024,.039)*(.14+v*v);
        let veil=vec3f(.007,.12,.106)*pow(v,4.);
        let trunk=cloud(vec2f(17.*q.x+sin(q.y+q.x*5.)*.31-.016*t,.81*q.y));
        let sprig=cloud(q*vec2f(12.,21.)+.027*t)+.34*cloud(q*vec2f(29.,46.)-.014*t);
        let shade=.6+.42*smoothstep(.24,.72,trunk);
        let beam=(.039+.36*sunlit)*(.41+.49*sprig);
        let soft=exp(-10.76*d);
        let light=wash*(beam*shade+.74*soft+.031*sprig)*smoothstep(.43,.96,.85+q.y);
        let flecks=pow(smoothstep(.81,1.21,sprig),4.);
        let mist=.68*veil+shadow+.81*light+wash*flecks*(.076+.34*soft);
        let centre=smoothstep(.22,.36,m.phrase.z)*m.score.z;
        let triumph=vec3f(.53,.27,.14)*exp(-5.6*length(point))*(.38+v+sprig);
        let airlight=smoothstep(.071,.91,m.bow.w);
        field+=garden(m)*((f.x+f.w)*mist*airlight+centre*(shadow+triumph));
    }
    if still>.001 {field+=choir(point,m)*still;}
    if f.z>.001 {field+=hall(point,m)*f.z*(1.-max(max(groove(m),vault(m)),max(flight,garden(m))))*(1.-max(cut(m),street(m)));}
    let cathedral=vault(m);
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
        let color=mix(vec3f(.006,.16,.84),vec3f(1.52,.033,.002),smoothstep(.63,.84,m.memory));
        let pressure=smoothstep(.169,.36,m.power.x);
        let haze=color*exp(-3.1*length(point))*(.076+.24*c*c)*(.16+.81*pressure);
        field=mix(field,mix(floorColor+flame(m)*.17*distance,haze,f.z),cathedral);
    }
    let top=max(0.,1.-length(point-vec2f(-.19,.39)));
    field+=f.w*(1.-lyric(m))*vec3f(.004,.071,.094)*top*top*(.18+.38*cloud(point*vec2f(8.,2.)+m.flow*.052));
    let city=street(m);
    if city>.001 {
        let center=.13*sin(.24*m.flow);
        let d=abs(point.x-center);
        let red=vec3f(1.27,.018,.043);
        let glow=vec3f(.026,.34,.94);
        let fog=cloud(point*vec2f(5.,9.)-.071*m.flow)+.42*cloud(point*vec2f(13.,17.)+.051*m.flow);
        let sky=glow*.056*exp(-3.*abs(point.y))+.053*red*exp(-2.*d);
        let light=vec3f(.114,.26,.71)*exp(-3.8*length(point-vec2f(center,.061)))*(.14+.49*fog);
        let canopy=vec3f(.16,.017,.17)*pow(max(.0,fog),3.);
        let lamp=exp(-8.*length(point-vec2f(.12,.17)))*vec3f(.93,.19,.051);
        let y=max(.0,-point.y);
        let road=glow*exp(-118.*abs(.84*y-abs(point.x)))*(.16+.47*m.power.y);
        let line=point.x+.023*sin(.26*m.flow);
        let mask=floor(line*58.);
        let roof=-.061+.079*dust(vec2f(mask,.172));
        let horizon=1.-smoothstep(roof-.002,roof+.001,point.y);
        let windows=floor(vec2f(line*314.,point.y*296.));
        let flicker=pow(dust(windows),26.);
        let haze=vec3f(.39,.46,.59)*exp(-28.*abs(point.y+.054));
        let distant=haze*.18+vec3f(.27,.11,.044)*flicker;
        let night=(sky+light+road+canopy+lamp*.046)*.81;
        field=mix(field,mix(night,distant,horizon),city);
    }
    if groove(m)>.72 {
        let tint=vec3f(.001,.003,.017)*(.73+.27*sin(point.x*5.));
        let v=length(point*vec2f(.87,1.));
        let gold=vec3f(.61,.271,.049);
        let light=exp(-v*3.7)*gold;
        let navy=vec3f(.00051,.00041,.0021);
        let room=showtime(m);
        let uv2=point;
        let cell=uv2*58.;
        let p=floor(cell);
        let id=dust(p);
        let flash=pow(id,31.);
        let arm=pow(max(.0,.5+.5*sin(p.x*4.61+p.y*7.1+m.flow*1.08)),5.);
        let mote=length(fract(cell)-.5);
        let sparkle=exp(-mote*24.)*flash*(.41+arm*2.7);
        let fog=cloud(uv2*vec2f(3.,6.)+m.flow*.034);
        let hue=vec3f(.74,.021,.22);
        let glint=vec3f(.81,.92,1.44)*sparkle;
        let dusk=vec3f(.012,.004,.13)*pow(fog,3.);
        let width=point.x+.17*sin(m.flow*.1);
        let zone=exp(-8.*abs(point.y-.09*sin(3.4*width+.21*m.flow)));
        let foam=zone*pow(max(.0,fog),3.)*vec3f(.16,.016,.51);
        let sky=tint+light*.011+glint*1.73+dusk+foam;
        let bank=exp(-18.*abs(point.y+.221));
        let glow=exp(-41.*abs(point.y));
        let horizon=hue*bank*(.16+.23*bridge(m));
        let midnight=navy+glow*hue*.037+glint*(.31+.9*m.tone.w);
        let bg=mix(midnight,sky+horizon,.21+.79*room);
        field=mix(field,bg,groove(m));
    }
    let ridge=fault(m);
    field*=1.-max(ridge,.98*silver(m)*f.w);
    let crest=storm(m);
    let pond=duet(m)*(f.x+f.y);
    if pond>.001 {
        let q=point-vec2f(.02+.043*sin(.13*m.flow),.103);
        let d=length(q);
        let paper=cloud(q*vec2f(4.17,8.61)+m.flow*.049)+.39*cloud(q*vec2f(11.,29.1)-m.flow*.046);
        let sky=vec3f(.013,.037,.071)*pow(max(.0,paper),2.3);
        let moon=.137+.047*m.arc.y;
        let shadow=1.-smoothstep(moon-.0012,moon+.001,d);
        let col=mix(vec3f(.11,.012,.002),vec3f(1.22,.13,.010),.47+.47*paper);
        let glow=vec3f(.47,.048,.009)*exp(-8.41*abs(d-moon))*(.34+.4*paper);
        let sun=mix(sky,col,shadow)+glow;
        let haze=exp(-abs(q.y+.29)*17.)*(.1+.56*paper);
        let flecks=pow(dust(floor(q*172.)),146.);
        field=mix(field,sun+haze*vec3f(.014,.047,.036)+vec3f(1.,.59,.13)*flecks*.51,pond);
    }
    if crest>.001 {
        let flame=vec3f(1.41,.044,.009);
        let paper=vec3f(1.61,1.19,.67);
        let mist=vec3f(.001,.004,.008);
        let reply=exchange(m);
        let after=smoothstep(.58,.88,m.memory);
        let grain=dust(floor(point*size.y*.68));
        let patina=cloud(point*5.3)+.32*cloud(point*12.87+m.flow*.077);
        let blur=cloud(vec2f(2.*point.x,point.y*19.)+m.flow*.021);
        let spot=mix(vec2f(.21+.052*sin(.09*m.flow),.188),vec2f(.12,.052),reply);
        let lens=length(point-spot);
        let r=.152+.14*reply+.039*bridge(m);
        let hot=1.-smoothstep(r-.001,r+.001,lens);
        let vig=exp(-2.33*length(point));
        let shade=mix(paper,mist,.015+.985*after);
        let gold=vec3f(1.21,.67,.087);
        let disc=mix(flame,gold,reply*.31);
        let wisp=smoothstep(.59,.77,cloud(point*vec2f(6.,42.)+patina*.26-.043*m.flow));
        let wash=mix(shade*(.72+.19*patina+.24*blur),disc,hot)+gold*wisp*(.14-.12*after);
        let horizon=mix(vec3f(.003,.012,.057),wash,smoothstep(-.29,-.16,point.y));
        field=mix(field,horizon*(.76+.22*grain)*(.53+.53*vig),crest);
    }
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
        let disturbance=wave.y*.56+.19*pulse(m,.099+below*.441).x;
        let q=vec2f(point.x+below*.55*wave.x, waterline+below*(1.14+disturbance)+.011*wave.y);
        let uv2=q*vec2f(size.y/size.x,-1.)+.5;
        let echo=sampleFilm(uv2,deck);
        if ocean(m)>.6 {field+=seaTouch(point,m,wave);}
        let lightLine=vec3f(.014,.013,.019)*lake;
        field+=lake*(echo.rgb+lightLine)*(.084+pow(max(0.,.55+wave.y),3.)*1.22);
        field+=mix(vec3f(.29,.52,.73),vec3f(1.,.47,.16),flight)*lake*(.41+flight)*pow(max(0.,.45+wave.y+.33*wave.x),12.);
    }
    var reflected=vec3f(0.);
    if city>.02 && point.y<-.225 {
        let depth=-point.y-.296;
        let noise=ripples(vec2f(point.x,abs(depth)),m.flow);
        let water=vec2f(point.x+.043*noise.x,point.y+2.44*depth+.057*noise.y+.014);
        let mirrored=sampleFilm(water*vec2f(size.y/size.x,-1.)+.5,deck);
        let strip=1.-smoothstep(.29,.74,abs(point.x));
        reflected=mirrored.rgb*strip*(.37+.51*noise.y)*city*smoothstep(.0,.03,depth);
    }
    if groove(m)>.72 && point.y<-.22 {
        let water=-point.y-.22;
        let wave=ripples(vec2f(point.x,water),m.flow);
        let q=vec2f(point.x+wave.x*(.23+water),point.y+water*(2.4+wave.y*.6)+.026*wave.y);
        let glow=sampleFilm(q*vec2f(size.y/size.x,-1.)+.5,deck);
        let tone=prism(fract(.61*point.x+.16*m.flow+.16*wave.x));
        let shine=pow(max(.0,.47+.33*wave.x+.87*wave.y),5.);
        let river=glow.rgb*(.33+shine*2.69)+tone*shine;
        reflected+=river*showtime(m)*smoothstep(.0,.057,water);
    }
    let balance=vec3f(1.)+m.lens.w*vec3f(.42,.036,-.45);
    let raw=(field*(.18+.82*m.lens.y)*(1.-g.a)+body*(1.19+.37*f.y)+bloom*.026+reflected)*exposure*balance;
    let gate=mix(smoothstep(.0,.17,busy),smoothstep(.51,.98,busy),unspoken(m));
    let grain=dust(floor(point*size.y))-.5;
    let film=1.-exp(-raw*(1.27+.11*grain));
    let print=smoothstep(.55,.68,m.memory)*cut(m)*f.y*(1.-street(m));
    let paper=vec3f(.84,.81,.72)*exp(-sqrt(raw.brr+.09*raw.rgb)*5.03);
    let copper=garden(m)*f.z*(1.-smoothstep(.12,.32,m.phrase.z));
    let ink=max(copper,smoothstep(.71,.92,m.memory)*ridge*fast(m)*f.z);
    let crease=.093+.735*uv.x+.035*sin(23.*point.y)+.054*film.g;
    let relief=mix(paper,vec3f(1.,.97,.87)*exp(-raw.brr*2.2-raw.rrg*.9),copper);
    let dawn=smoothstep(.06,.63,m.bow.w);
    let firstLight=mix(vec3f(.8,.72,.78),vec3f(1.),dawn);
    let finished=film*mix(vec3f(1.),firstLight,garden(m));
    let finalColor=mix(finished,relief,smoothstep(crease-.043,crease+.043,max(print,ink)));
    let picture=max(vec3f(0.),finalColor*(1.-.34*dot(point,point))+.006*grain)*gate*m.lens.z;
    if m.words.z>.0 && m.words.x<m.words.y+.24 {
        return recital(m,point,picture);
    }
    return picture;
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
