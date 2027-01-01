// Keep two pairs in registers. A third sheet no longer forces another
// traversal of the voxel grid and both detail trees.
var<private> first: Sheet;
var<private> second: Sheet;
var<private> third: Sheet;
var<private> fourth: Sheet;
fn cutoff()->f32 {return select(1e30,fourth.key,layers==4u);}

fn retain_sheet(sheet: Sheet) {
    var pending = sheet;
    if (layers == 0u || before(pending,first)) {
        let old = first;
        first = pending;
        pending = old;
    }
    if (layers == 1u || before(pending,second)) {
        let old = second;
        second = pending;
        pending = old;
    }
    if (layers == 2u || before(pending,third)) {
        let old = third;
        third = pending;
        pending = old;
    }
    if (layers == 3u || before(pending,fourth)) {fourth=pending;}
    if (layers == 4u) {overflow=true;}
    else {layers++;}
}

fn resolve_layers() {
    if(!charge(layers*6u)){return;}
    if (layers > 0u) {composite(first);}
    if (layers > 1u) {composite(second);}
    // Preserve the original saturation test after every pair.
    if (DETAILS || accum.a<OPAQUE_ALPHA) {
        if (layers > 2u) {composite(third);}
        if (layers > 3u) {composite(fourth);}
    }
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
        // A mixed ray uses the same sixteen-sheet boundary as drag_deep.
        batches++;
        if (!overflow || ((!DETAILS || batches%4u==0u) && accum.a>=OPAQUE_ALPHA) || work>32768u) {break;}
    }
    return background;
}
