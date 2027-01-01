const WINDOW=16u;
var<workgroup> colors:array<array<vec4<f32>,32>,WINDOW>;
var<workgroup> keys:array<array<vec2<u32>,32>,WINDOW>;
fn load_sheet(i:u32)->Sheet {
    let key=keys[i][lane];
    return Sheet(colors[i][lane],bitcast<f32>(key.x),key.y);
}
fn store_sheet(i:u32,s:Sheet){
    colors[i][lane]=s.color;
    keys[i][lane]=vec2(bitcast<u32>(s.key),s.order);
}
