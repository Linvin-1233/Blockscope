// A block face and its hit lie within the same three-cell cube. Once
// travel passes a centroid by six blocks no later hit can precede it.
// Keep the unresolved suffix sorted, even across water and model hits.
var<private> head:u32;
var<private> retired:u32;
var<private> saturated:bool;
fn cutoff()->f32 {return 1e30;}

fn retire(){
    // Preserve the original backend's batch boundary for the final ULP.
    if(!saturated){
        composite(load_sheet(head));
        retired++;
        saturated=(retired%REPLAY_BATCH==0u && accum.a>=OPAQUE_ALPHA);
        if(saturated){
            // No more sheets will be composited. Only the final background
            // can still contribute, by at most 2^-24 times its radiance.
            // Enclose even the additive portal layers and rounding error.
            let scaled=accum*255.+0.5;
            resolved=accum.a==1. || all(floor(scaled-0.002)==floor(scaled+0.002));
        }
    }
    head=(head+1u)%WINDOW;
    layers--;
}

fn retain_sheet(sheet:Sheet) {
    // A later oversized hit may force sample ordering. In that case
    // complete the first visibility pass before committing any color.
    if(layers==WINDOW && !overflow &&
       (sample_order || cursor_order!=0u || (grid.words[grid.size.w+65u]&2u)==0u)){
        let start=layers;
        let limit=cell_depth-6.;
        while(layers>0u && load_sheet(head).key<limit){
            retire();
        }
        // A rolling window can stay full for the entire ray. Bound the
        // per-lane worst case (load, compare and move for each slot) even
        // when the actual, usually sorted work fits the dispatch budget.
        if(work+retired*3u*WINDOW>=32768u){_=charge(32768u);resolved=true;return;}
        if(!charge((start-layers)*6u)){resolved=true;return;}
    }
    var i=layers;
    if(i==WINDOW){
        // An exceptionally crowded interval still uses cursor replay.
        overflow=true;
        i--;
        if(!before(sheet,load_sheet((head+i)%WINDOW))){return;}
    }else{layers++;}
    while(i>0u && before(sheet,load_sheet((head+i-1u)%WINDOW))){
        store_sheet((head+i)%WINDOW,load_sheet((head+i-1u)%WINDOW));
        i--;
    }
    store_sheet((head+i)%WINDOW,sheet);
}

fn trace_layers(pixel:vec4<f32>)->vec4<f32>{
    var background=vec4(0.);
    loop {
        sequence=0u;
        overflow=false;
        background=trace_batch(pixel);
        if(restart){restart=false;sample_order=true;reset_batch();continue;}
        if(!charge(layers*6u)){break;}
        while(layers>0u){retire();}
        if(!overflow || accum.a>=OPAQUE_ALPHA || work>32768u){break;}
    }
    return background;
}
