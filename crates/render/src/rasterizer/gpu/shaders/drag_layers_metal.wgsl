// Keep the nearest batch after the cursor. A later cell can contribute a
// smaller centroid key, so replacement must consider the entire batch.
var<private> sheets: array<Sheet,16>;
var<private> last_key:f32;
fn cutoff()->f32 {return select(1e30,last_key,layers==16u);}

fn retain_sheet(sheet: Sheet) {
    if (layers < 16u) {
        last_key=select(max(last_key,sheet.key),sheet.key,layers==0u);
        sheets[layers] = sheet;
        layers++;
        return;
    }
    overflow = true;
    var far = 0u;
    for (var i=1u; i<16u; i++) {
        if (before(sheets[far], sheets[i])) {far=i;}
    }
    if (before(sheet, sheets[far])) {sheets[far]=sheet;}
}

fn resolve_layers() {
    if(!charge(layers*6u)){return;}
    for (var i=1u; i<layers; i++) {
        let sheet = sheets[i];
        var n = i;
        while (n > 0u && before(sheet, sheets[n - 1u])) {
            sheets[n] = sheets[n - 1u];
            n--;
        }
        sheets[n] = sheet;
    }
    for (var i=0u; i<layers; i++) {composite(sheets[i]);}
    layers = 0u;
}

// On Metal it pays to keep the common opaque case outside the replay loop.
fn trace_layers(pixel:vec4<f32>) -> vec4<f32> {
    var background=trace_batch(pixel);
    if (sequence==0u && !restart) {return background;}
    loop {
        if(!restart){
            resolve_layers();
            if(!overflow || accum.a>=OPAQUE_ALPHA || work>32768u){break;}
        }
        restart=false;
        reset_batch();
        background=trace_batch(pixel);
    }
    return background;
}
