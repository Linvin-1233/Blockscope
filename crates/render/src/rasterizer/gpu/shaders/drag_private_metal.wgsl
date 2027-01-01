// Keep the sort keys contiguous so BVH cutoff probes need no color load.
const WINDOW=16u;
var<private> colors:array<vec4<f32>,WINDOW>;
var<private> keys:array<vec2<u32>,WINDOW>;
fn load_sheet(i:u32)->Sheet {
    return Sheet(colors[i],bitcast<f32>(keys[i].x),keys[i].y);
}
fn store_sheet(i:u32,s:Sheet){
    colors[i]=s.color;
    keys[i]=vec2(bitcast<u32>(s.key),s.order);
}
