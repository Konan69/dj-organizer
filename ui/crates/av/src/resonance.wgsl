const TAU = 6.283185307;
const PI = 3.141592654;

struct Photon {
    @builtin(position) position: vec4f,
    @location(0) energy: vec3f,
}

fn rotate(v: vec2f, a: f32) -> vec2f {
    let s = sin(a);
    let c = cos(a);
    return vec2f(c*v.x-s*v.y, s*v.x+c*v.y);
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

@vertex fn strand(@builtin(vertex_index) vertexIndex:u32, @builtin(instance_index) strandIndex:u32)->Photon {
    let u = f32(vertexIndex)/512.;
    let a = stage.decks[0];
    let b = stage.decks[1];
    let left = stage.direction[0];
    let right = stage.direction[1];
    let total = a.mixer.x + b.mixer.x;
    let w = b.mixer.x/max(0.00001,total);
    let energy = mix(a.levels,b.levels,w);
    let shape = mix(a.shape,b.shape,w);
    let motion = mix(left.motion,right.motion,w);
    let filterAmount = mix(a.mixer.y,b.mixer.y,w);
    let stereo = mix(a.change.x,b.change.x,w);
    let travel = stage.view.w;
    let pulse = mix(exp(-fract(a.clock.y)*10.),exp(-fract(b.clock.y)*10.),w);
    let pitch = mix(a.pitch[1], b.pitch[1], w);
    let beatLight = 0.22*pulse + 0.67*energy.w + 0.4*motion.y;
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
    let scatter = 0.00026+wide*(0.017+0.099*choir)*(0.42+0.68*energy.z);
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
        p=mix(p,bone,extrusion);
        weight=0.026*pow(1.-twig,4.)*extrusion;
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
    let yaw = stage.view.z;
    let xp = rotate(p.xz,yaw);
    let cam = camera(travel,grade,shape.z);
    let eye = vec3f(rotate(vec2f(xp.x,p.y+cam.z),cam.y),xp.y+cam.x);
    let distance = max(eye.z,0.03);
    let pos = eye.xy*vec2f(stage.view.y/stage.view.x,1.)*2.65;
    let hueBase = 0.42+0.57*grade+0.085*shape.w;
    let iridescence = 0.018*(eye.z-4.5)+0.048*chroma+0.014*wide+0.1*filterAmount;
    let tint = hue(hueBase+iridescence);
    let rim = hue(hueBase+0.27+0.06*chroma);
    let dye = mix(tint,rim,smoothstep(0.75,0.77,r));
    let aura = (0.46+0.88*energy.y+0.66*beatLight)*exp(-max(0.,eye.z-4.)*0.41);
    if id>=816u {weight*=(1.-hush)*(1.-0.87*pair);}
    let alpha = weight*aura*(0.70+0.64*chroma)*smoothstep(0.1,1.1,distance);
    let rays = smoothstep(0.62,0.9,seed);
    let sparkle = pow(max(0.,cos(theta*31.+seed*5.+tide)),52.);
    let grain = max(smoothstep(0.73,0.9,grade),choir);
    let power = (dye+0.005)*alpha*(0.80+1.55*rays*sparkle)*mix(1.,11.*pow(jitter,10.),grain);
    return Photon(vec4f(pos,distance-0.03,distance),power);
}

@fragment fn light(in: Photon) -> @location(0) vec4f {
    return vec4f(in.energy,0.);
}

@group(1) @binding(0) var exposure: texture_2d<f32>;
@group(1) @binding(1) var lens: sampler;

fn sampleLight(uv:vec2f)->vec3f {
    return textureSampleLevel(exposure,lens,uv,0.).rgb;
}

fn noise(p: vec2f) -> f32 {
    let cell=vec2i(floor(p));
    let k=bitcast<u32>(cell.x)+27193u*bitcast<u32>(cell.y);
    let f=fract(p);
    let v=f*f*(3.-2.*f);
    return mix(mix(random(k),random(k+1u),v.x),mix(random(k+27193u),random(k+27194u),v.x),v.y);
}

// The same camera projects the luminous curves and the solid folds.
fn camera(flow:f32, grade:f32, width:f32)->vec3f {
    let thrust=smoothstep(0.35,0.93,sin(flow*0.63+grade*9.));
    let bank=0.47*sin(flow*0.37)*smoothstep(0.27,0.65,width);
    return vec3f(4.6-2.45*thrust, bank, 0.19+0.55*sin(flow*0.54)*width);
}

fn mineral(p:vec3f, phase:f32, growth:f32, vault:f32)->vec2f {
    var q=vec3f(abs(p.x),p.y,p.z);
    let angle=atan2(q.y,q.x+0.0001);
    let cut=PI/4.;
    let facet=round(angle/cut);
    let folded=rotate(q.xy,-cut*facet);
    q=vec3f(mix(vec2f(q.x,abs(q.y)),vec2f(folded.x,abs(folded.y)),vault),q.z);
    let lengthwise=p.z+phase*1.9;
    q.x-=3.75+0.64*sin(lengthwise*0.67)-growth;
    q.y-=0.57;
    q.z=abs(fract(lengthwise/7.+0.5)-0.5)*7.;
    var scale=1.;
    var seam=4.;
    for (var i=0;i<4;i++){
        q=abs(q);
        q=vec3f(rotate(q.xy,0.39+0.17*growth),q.z);
        q=vec3f(q.x,rotate(q.yz,0.61+0.33*sin(phase*0.25+f32(i))));
        q=abs(q);
        q=vec3f(max(q.x,q.z),q.y,min(q.x,q.z));
        seam=min(seam,q.z/scale);
        q=q*2.1-vec3f(2.35,1.15,0.86);
        scale*=2.1;
    }
    let box=abs(q)-vec3f(2.3,0.99,1.23);
    let d=(length(max(box,vec3f(0.)))+min(0.,max(max(box.x,box.y),box.z)))/scale;
    return vec2f(max(d,mix(1.46,0.43,vault)-mix(abs(p.x),length(p.xy),vault)),seam);
}

fn grotto(point:vec2f,flow:f32,tint:vec3f,bass:f32,grade:f32,flash:f32,cam:vec3f, vault:f32)->vec3f {
    let v=normalize(vec3f(rotate(point,-cam.y)*2.,2.65));
    let turn=rotate(v.xz,-stage.view.z);
    let rd=vec3f(turn.x,v.y,turn.y);
    let eye=rotate(vec2f(0.,-cam.x),-stage.view.z);
    let ro=vec3f(eye.x,-cam.z,eye.y);
    var dist=0.2;
    let phase=flow*0.61;
    let growth=0.42+0.78*sin(phase*0.57)+0.52*bass;
    var hit=vec2f(0.);
    var fog=0.;
    for(var i=0;i<64;i++){
        hit=mineral(ro+dist*rd,phase,growth,vault);
        if hit.x<0.00083*dist || dist>26. {break;}
        fog+=0.0029*exp(-8.*hit.x);
        dist+=max(hit.x*0.89,0.002);
    }
    let pos=ro+dist*rd;
    var color=tint*(fog*0.45+0.002);
    if hit.x<0.00083*dist && dist<26. {
        let e=vec2f(0.0011,-0.0011)*dist;
        let n=normalize(e.xyy*mineral(pos+e.xyy,phase,growth,vault).x+
                        e.yyx*mineral(pos+e.yyx,phase,growth,vault).x+
                        e.yxy*mineral(pos+e.yxy,phase,growth,vault).x+
                        e.xxx*mineral(pos+e.xxx,phase,growth,vault).x);
        let reflected=reflect(rd,n);
        let facing=max(0.,dot(n,normalize(-pos)));
        let rim=pow(max(0.,1.-abs(dot(rd,n))),3.);
        let vein=exp(-178.*hit.y);
        let dye=hue(0.068*pos.z-0.73*grade+0.39*n.y);
        let strip=pow(1.-abs(reflected.y),17.)+pow(abs(reflected.z),21.);
        let light=pow(max(0.,dot(reflected,normalize(vec3f(0.,0.9,-0.4)))),22.);
        let chase=pow(max(0.,cos(length(pos.xy)*2.8+pos.z*1.3+flow*3.8)),9.);
        let glossy=(0.023+0.31*facing+0.15*rim)*mix(tint,dye,0.54);
        let gold=mix(tint,vec3f(1.,0.31,0.035),0.82);
        let flake=0.10+0.94*pow(abs(cos(9.*pos.x+3.*pos.y+phase+sin(18.*pos.z))),8.);
        color+=((glossy*0.65+(0.26+2.3*chase)*strip*gold*flake+light*flake*1.43+
            vein*(0.04+1.1*chase)*tint)*(0.37+flash*0.79)*exp(-0.11*dist));
    }
    return color;
}

fn terrain(uv: vec2f, point:vec2f, flow:f32, tint:vec3f, bass:f32) -> vec3f {
    let horizon=0.65;
    let h=uv.y-horizon;
    let horizonGlow=exp(-15.*abs(h));
    let sky=noise(point*vec2f(3.,6.)+flow*0.01)+0.46*noise(point*vec2f(9.,24.));
    let cloud=0.004*(0.14+sky*sky)*tint;
    var c=cloud + 0.006*horizonGlow*tint;
    if h>0. {
        let pos=vec2f(point.x,1.)/(h+0.04);
        let st=pos*vec2f(2.8,7.4)+vec2f(0.,flow*1.7);
        let ripple=noise(st)+0.49*noise(2.86*st)+0.24*noise(7.4*st)-0.851;
        let p=vec2f(uv.x,2.*horizon-uv.y)+vec2f(ripple*0.04,ripple*0.094)*(0.13+4.3*h);
        let reflected=sampleLight(p)+sampleLight(p+vec2f(0.005,0.013))+sampleLight(p-vec2f(0.006,0.017));
        let light=exp(-7.*abs(point.x))/(1.+h*7.);
        c+=vec3f(0.003,0.004,0.009)*horizonGlow;
        c+=(0.028+0.06*bass)*tint*light*pow(max(0.,1.+ripple),3.);
        c+=min(vec3f(3.),reflected)*(0.22+0.11*ripple)*exp(-h*5.2)*smoothstep(0.,0.04,h);
    }
    return c;
}

fn scene(point:vec2f,weights:vec2f) -> vec3f {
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
    let color=mix(stage.direction[0].motion.z,stage.direction[1].motion.z,weights.y);
    let levels=mix(stage.decks[0].levels,stage.decks[1].levels,weights.y);
    let bass=levels.x;
    let tint=hue(0.54+color*0.5)+0.058;
    let room=terrain(uv,point,stage.view.w,tint,bass);
    let flash=levels.w;
    let shape=mix(stage.decks[0].shape,stage.decks[1].shape,weights.y);
    let vault=smoothstep(0.40,0.73,shape.y)*smoothstep(0.62,0.82,shape.x);
    let cam=camera(stage.view.w,color,shape.z);
    let crystal=smoothstep(0.16,0.36,color)*(1.-smoothstep(0.43,0.64,color));
    var rock=vec3f(0.);
    if crystal>0.001 {rock=grotto(point,stage.view.w,tint,bass,color,flash,cam,vault)*crystal;}
    var stars=vec3f(0.);
    for(var j=1;j<=10;j++) {
        let h=f32(j);
        let uvx=vec2f(h*h*0.37,0.)*pixel;
        let uvy=vec2f(0.,h*h*0.62)*pixel;
        stars+=max(vec3f(0.),max(max(sampleLight(uv+uvx),sampleLight(uv-uvx)),max(sampleLight(uv+uvy),sampleLight(uv-uvy)))-1.5)*(1.-h*0.093);
    }
    let bloom=halo*0.037+stars*0.16;
    let film=(4.75*sharp+bloom*1.28)*size.y/540.+room*(1.-vault)+rock;
    let peak=max(film.x,max(film.y,film.z));
    let bleach=max(1.-smoothstep(0.1,0.23,color),smoothstep(0.59,0.8,color));
    let ink=dot(film,vec3f(0.4,0.5,0.35));
    let reversal=(1.-smoothstep(0.045,0.135,color))*smoothstep(-0.5,0.56,cos(stage.view.w*1.07));
    let front=length(point)+0.087*sin(point.x*9.+stage.view.w)+0.14*noise(point*6.)-0.16*min(1.,ink);
    let negative=smoothstep(front-0.075,front+0.075,1.75*reversal-0.34);
    let intensity=smoothstep(0.001,0.19,levels.x+levels.y+levels.z);
    let positive=mix(1.-exp(-film-0.042*peak*peak),1.-exp(-vec3f(0.61,1.29,1.72)*ink*1.75),bleach);
    return intensity*mix(positive,vec3f(0.92,0.95,0.96)*exp(-vec3f(1.5,0.86,0.72)*ink*7.3),negative);
}
