const DEEP=true;

// The last retained depth bounds the next BVH search even when the batch
// is not opaque: any omitted layer will be visited after the cursor moves.
var<private> kept:array<Sheet,16>;
fn cutoff()->f32 {
    if(layers<16u){return 1e30;}
    let t=kept[15].key+block_entry;
    return t+0.000002+abs(t)*0.0000005;
}
fn retain_sheet(sheet:Sheet){
    var i=layers;
    if(i==16u){
        overflow=true;
        if(!before(sheet,kept[15])){return;}
        i--;
    }else{layers++;}
    while(i>0u && before(sheet,kept[i-1u])){
        kept[i]=kept[i-1u];
        i--;
    }
    kept[i]=sheet;
}
fn trace_layers(pixel:vec4<f32>)->vec4<f32>{
    var background=vec4(0.);
    loop {
        reset_batch();
        background=trace_batch(pixel);
        if(restart){restart=false;continue;}
        for(var i=0u;i<layers;i++){composite(kept[i]);}
        if(!overflow || accum.a>=1.-0x1p-11 || work>32768u){break;}
    }
    return background;
}
