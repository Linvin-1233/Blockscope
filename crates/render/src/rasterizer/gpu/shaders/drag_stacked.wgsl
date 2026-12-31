// A block face and its hit lie within the same three-cell cube. Once
// travel passes a centroid by six blocks no later hit can precede it.
// Keep the unresolved suffix sorted, even across water and model hits.
var<private> pending_layers:array<Sheet,16>;
var<private> head:u32;
var<private> retired:u32;
var<private> saturated:bool;
fn cutoff()->f32 {return 1e30;}

fn retire(){
    // Preserve the original backend's batch boundary for the final ULP.
    if(!saturated){
        composite(pending_layers[head]);
        retired++;
        saturated=(retired%REPLAY_BATCH==0u && accum.a>=1.-0x1p-24);
        if(saturated){
            // No more sheets will be composited. Only the final background
            // can still contribute, by at most 2^-24 times its radiance.
            // Enclose even the additive portal layers and rounding error.
            let scaled=accum*255.+0.5;
            resolved=accum.a==1. || all(floor(scaled-0.002)==floor(scaled+0.002));
        }
    }
    head=(head+1u)&15u;
    layers--;
}

fn retain_sheet(sheet:Sheet) {
    if(layers==16u && !overflow){
        let start=layers;
        while(layers>0u && pending_layers[head].key<cell_depth-6.){
            retire();
        }
        if(!charge((start-layers)*6u)){return;}
    }
    var i=layers;
    if(i==16u){
        // An exceptionally crowded interval still uses cursor replay.
        overflow=true;
        i--;
        if(!before(sheet,pending_layers[(head+i)&15u])){return;}
    }else{layers++;}
    while(i>0u && before(sheet,pending_layers[(head+i-1u)&15u])){
        pending_layers[(head+i)&15u]=pending_layers[(head+i-1u)&15u];
        i--;
    }
    pending_layers[(head+i)&15u]=sheet;
}

fn trace_layers(pixel:vec4<f32>)->vec4<f32>{
    var background=vec4(0.);
    loop {
        sequence=0u;
        overflow=false;
        background=trace_batch(pixel);
        if(!charge(layers*6u)){break;}
        while(layers>0u){retire();}
        if(!overflow || accum.a>=1.-0x1p-24 || work>32768u){break;}
    }
    return background;
}
