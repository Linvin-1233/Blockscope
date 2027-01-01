// Two register slots avoid spilling an indexed array per invocation.
var<private> first: Sheet;
var<private> second: Sheet;
fn cutoff()->f32 {return select(1e30,second.key,layers==2u);}

fn retain_sheet(sheet: Sheet) {
    var pending = sheet;
    if (layers == 0u || before(pending,first)) {
        let old = first;
        first = pending;
        pending = old;
    }
    if (layers == 1u || before(pending,second)) {second=pending;}
    if (layers == 2u) {overflow=true;}
    else {layers++;}
}

fn resolve_layers() {
    if(!charge(layers*6u)){return;}
    if (layers > 0u) {composite(first);}
    if (layers > 1u) {composite(second);}
    layers = 0u;
}

// A single traversal call site avoids duplicating the cell loop on Vulkan.
fn trace_layers(pixel:vec4<f32>) -> vec4<f32> {
    var background=vec4(0.);
    var batches=0u;
    loop {
        sequence=0u;
        overflow=false;
        background=trace_batch(pixel);
        if(restart){restart=false;reset_batch();continue;}
        resolve_layers();
        // Mixed rays test saturation after sixteen sheets, even when
        // register replay resolves just two sheets per traversal.
        batches++;
        if (!overflow || ((!DETAILS || batches%8u==0u) && accum.a>=OPAQUE_ALPHA) || work>32768u) {break;}
    }
    return background;
}
