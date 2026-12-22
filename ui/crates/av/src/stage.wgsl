struct Voice {
    clock: vec4f,
    levels: vec4f,
    shape: vec4f,
    change: vec4f,
    pitch: array<vec4f, 3>,
    mixer: vec4f,
}
struct Direction {
    previous: vec4f,
    next: vec4f,
    motion: vec4f,
}
struct Parts {
    drums: vec4f,
    voices: vec4f,
    arc: vec4f,
    focus: vec4f,
    identity: vec4f,
}
struct Performance {
    power: vec4f,
    bass: array<vec4f,8>,
    body: array<vec4f,8>,
    melody: array<vec4f,8>,
    air: array<vec4f,8>,
    character: vec4f,
    pattern: array<vec4f,16>,
    refrain: vec4f,
    original: array<vec4f,8>,
}
struct Trajectory {
    tone: vec4f,
    path: vec4f,
    story: vec4f,
    trail: array<vec4f,64>,
}
struct Words {
    timing: vec4f,
    glyphs: array<vec4f,128>,
}
struct Shot {
    cue: vec4f,
    lead: vec4f,
    image: vec4f,
    act: vec4f,
}
struct Frame {
    view: vec4f,
    decks: array<Voice, 2>,
    direction: array<Direction, 2>,
    parts: array<Parts, 2>,
    trace: array<vec4f, 513>,
    attacks: array<vec4f, 64>,
    music: array<Performance, 2>,
    spectrum: array<array<vec4f,128>,2>,
    activity: array<vec4f,2>,
    trajectory: array<Trajectory,2>,
    lyrics: array<Words,2>,
    shot: array<Shot,2>,
    strikes: array<array<vec4f,64>,2>,
    waves: array<array<vec4f,513>,2>,
}
@group(0) @binding(0) var<uniform> stage: Frame;
@group(0) @binding(1) var lettering: texture_2d_array<f32>;

@vertex fn vertex(@builtin(vertex_index) id: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3));
    return vec4f(p[id],0,1);
}

@fragment fn fragment(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let size = stage.view.xy;
    let point = (pixel.xy - 0.5*size)*vec2f(1,-1)/size.y;
    let gains = vec2f(stage.decks[0].mixer.x,stage.decks[1].mixer.x);
    let level = gains.x + gains.y;
    if level <= 0.00001 {return vec4f(0,0,0,1);}
    return vec4f(scene(point,gains/level)*min(1.,level),1.);
}
