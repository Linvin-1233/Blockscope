const DEEP=true;

// The last retained depth bounds the next BVH search even when the batch
// is not opaque: any omitted layer will be visited after the cursor moves.
fn cutoff()->f32 {
    if(layers<WINDOW){return 1e30;}
    let t=load_sheet(WINDOW-1u).key+block_entry;
    return t+0.000002+abs(t)*0.0000005;
}
fn retain_sheet(sheet:Sheet){
    var i=layers;
    if(i==WINDOW){
        overflow=true;
        if(!before(sheet,load_sheet(WINDOW-1u))){return;}
        i--;
    }else{layers++;}
    while(i>0u && before(sheet,load_sheet(i-1u))){
        store_sheet(i,load_sheet(i-1u));
        i--;
    }
    store_sheet(i,sheet);
}
fn trace_layers(pixel:vec4<f32>)->vec4<f32>{
    var background=vec4(0.);
    var total=0u;
    loop {
        reset_batch();
        background=trace_batch(pixel);
        if(restart){restart=false;continue;}
        for(var i=0u;i<layers;i++){composite(load_sheet(i));}
        total+=layers;
        if(!overflow || (total%16u==0u && accum.a>=1.-0x1p-11) || work>32768u){break;}
    }
    return background;
}
