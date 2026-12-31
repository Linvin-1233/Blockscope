@group(2) @binding(2) var<storage,read_write> status:atomic<u32>;
override COUNTED: bool = true;
override MEASURE_WORK: bool = false;
var<private> work:u32;
fn charge(n:u32)->bool {
    if(MEASURE_WORK){work+=n;return work<32768u;}
    if(!COUNTED){return true;}
    let prev=work;
    work+=n;
    // The dispatch bounds the first 128 visits per pixel. Reserve further
    // quanta globally, including large leaves crossing multiple boundaries.
    if((prev^work)<128u){return work<32768u;}
    if(work>=32768u ||
        (atomicAdd(&status,((work>>7u)-(prev>>7u))*4u)&0x4000002u)!=0u){
        work=32769u;
        atomicOr(&status,2u);
        return false;
    }
    return true;
}
fn complete(){
    var frame=0u;
    if(!OVERVIEW){frame=grid.words[grid.size.w+63u+select(0u,65536u,SPARSE)];}
    atomicOr(&status,1u|(frame<<27u));
}
