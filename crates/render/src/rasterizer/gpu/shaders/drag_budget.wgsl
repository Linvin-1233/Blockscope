@group(2) @binding(2) var<storage,read_write> status:atomic<u32>;
override MEASURE_WORK: bool = false;
var<private> work:u32;
fn reserve(quanta:u32)->bool {
    if(work>=32768u || (atomicAdd(&status,quanta*4u)&0x4000002u)!=0u){
        work=32769u;
        atomicOr(&status,2u);
        return false;
    }
    return true;
}

// A grid step cannot straddle more than one accounting boundary.
fn visit_cell()->bool {
    work++;
    // Dense Metal rays check for a failed retirement at the insertion site.
    if(METAL_DENSE && !MEASURE_WORK && (work&127u)!=0u){return true;}
    if(MEASURE_WORK || (work&127u)!=0u){return work<32768u;}
    return reserve(1u);
}

fn charge(n:u32)->bool {
    if(MEASURE_WORK){work+=n;return work<32768u;}
    let prev=work;
    work+=n;
    // The dispatch bounds the first 128 visits per pixel. Reserve further
    // quanta globally, including large leaves crossing multiple boundaries.
    if((prev^work)<128u){return work<32768u;}
    return reserve((work>>7u)-(prev>>7u));
}
fn complete(){
    var frame=0u;
    if(!OVERVIEW){frame=grid.words[grid.size.w+63u+select(0u,65536u,SPARSE)];}
    atomicOr(&status,1u|(frame<<27u));
}
