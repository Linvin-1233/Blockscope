const WINDOW=16u;
var<private> kept:array<Sheet,WINDOW>;
fn load_sheet(i:u32)->Sheet {return kept[i];}
fn store_sheet(i:u32,s:Sheet){kept[i]=s;}
