@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_mixed(@builtin(global_invocation_id) id:vec3<u32>){
    let pixel=id.xy+vec2<u32>(camera.size.zw);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    let center=vec2<f32>(pixel)+0.5;
    depth_limit=1e30;
    let back=cluster_blocks(vec4(center,0.,1.));
    finish_surface(pixel,center,back,false);
}

// The surface pass already resolved the entire opaque tree. Keeping its
// traversal out of this entry point lets the driver compile both in parallel.
@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_clips(@builtin(global_invocation_id) id:vec3<u32>,
               @builtin(num_workgroups) groups:vec3<u32>){
    let pixel=replay_target(id,groups);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    var background=vec4(0.);
    loop {
        reset_batch();
        depth_limit=replay_clip;
        let back=cluster_blocks(vec4(vec2<f32>(pixel)+0.5,0.,1.));
        background=select(replay_front,back,depth_limit<replay_clip || back.a>0.);
        for(var i=0u;i<layers;i++){composite(load_sheet(i));}
        if(!overflow || accum.a>=OPAQUE_ALPHA || work>32768u){break;}
    }
    let color=accum+(1.-accum.a)*background;
    store_pixel(pixel,floor(color*255.+0.5)/255.);
}
