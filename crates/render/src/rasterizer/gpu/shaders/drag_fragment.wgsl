@fragment
fn trace(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    if(all(pixel.xy-camera.size.zw<vec2(1.))){complete();}
    let color=ray(pixel);
    if(MEASURE_WORK){_=atomicAdd(&status,4u*work);}
    return color;
}
