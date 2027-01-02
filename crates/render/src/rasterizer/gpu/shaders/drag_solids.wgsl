// No fluid or translucent layer can require replay. On an exact contact
// the block owns the depth tie, as it does in the general second traversal.
fn finish_surface(pixel:vec2<u32>,center:vec2<f32>,back:vec4<f32>,painted:bool){
    let clip=depth_limit;
    let roots=pair(grid.size.w+46u);
    let front=detail_tree(center,roots.x,roots.y,false);
    let closer=depth_limit<clip || (back.a==0. && front.a>0.);
    if(painted && !closer){count_pixel();return;}
    let color=select(back,front,closer);
    store_pixel(pixel,floor(color*255.+0.5)/255.);
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_solids(@builtin(global_invocation_id) id: vec3<u32>) {
    if(all(id.xy==vec2(0u))){complete();}
    let pixel=id.xy+vec2<u32>(camera.size.zw);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    let center=vec2<f32>(pixel)+0.5;
    depth_limit=1e30;
    let back=cluster_blocks(vec4(center,0.,1.));
    finish_surface(pixel,center,back,false);
}
