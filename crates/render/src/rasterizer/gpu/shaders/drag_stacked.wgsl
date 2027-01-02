// A block face and its hit lie within the same three-cell cube. Once
// travel passes a centroid by six blocks no later hit can precede it.
// Keep the unresolved suffix sorted, even across water and model hits.
var<private> head:u32;
var<private> retired:u32;
fn cutoff()->f32 {return 1e30;}

fn retire(){
    // Preserve the original backend's batch boundary for the final ULP.
    if(!retired_full){
        composite(load_sheet(head));
        retired++;
        retired_full=(retired%REPLAY_BATCH==0u && accum.a>=OPAQUE_ALPHA);
        if(retired_full && !SHEETS){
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

// Keep the greatest key in a register. If a smaller key ever arrives
// behind an already committed one, discard the prefix and replay the ray.
var<private> held_color:vec4<f32>;
var<private> held_key:f32=-1e30;
var<private> committed:f32=-1e30;
var<private> sealed:bool;

fn stream_sheet(sheet:Sheet) {
    let swap=sheet.key<held_key;
    let color=select(held_color,sheet.color,swap);
    let key=min(held_key,sheet.key);
    overflow=overflow | (key<committed);
    committed=select(key,committed,sealed);
    held_key=max(held_key,sheet.key);
    held_color=select(sheet.color,held_color,swap);
    // Once the prefix is sealed, later hits only validate the order.
    let transmission=select(1.-accum.a,0.,sealed);
    accum+=transmission*color;

    if (accum.a>=1.-0x1p-9) {
        // Alpha already rounds to 255. Nearest alpha >= 3/8 for every nonzero
        // sample. In units of 2^-24 the residual drops from at most 32768
        // to one within 24 hits (round up at half a unit), then at
        // most 15 more to the batch boundary. Allow two rounding units per
        // hit plus conversion slack. Stop only inside one RGBA8 interval.
        let tail=(1.-accum.a+0.000008)*255.;
        let stable=all(fract(accum.rgb*255.+0.5)+tail<vec3(1.));
        let boundary=(sequence%REPLAY_BATCH==1u) & (accum.a>=OPAQUE_ALPHA);
        sealed=sealed | stable | boundary;
    }
}

fn retain_sheet(sheet:Sheet) {
    if(STREAM){stream_sheet(sheet);return;}
    // A later oversized hit may force sample ordering. In that case
    // complete the first visibility pass before committing any color.
    // Cached layouts prove that both centroids are inside their cell.
    let bounded=CACHED_SHEETS || (SHEETS && grid.words[grid.size.w+46u]!=0u);
    if(layers>=select(WINDOW,8u,bounded) && !overflow &&
       (!OVERSIZED || sample_order || cursor_order!=0u || (grid.words[grid.size.w+65u]&2u)==0u)){
        let start=layers;
        let limit=cell_depth-select(6.,2.,bounded);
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
