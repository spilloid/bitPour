declare const __TAURI__: {
  core:{invoke<T>(cmd:string,args?:object):Promise<T>},
  event:{listen<T>(event:string,callback:(e:{payload:T})=>void):Promise<unknown>}
}
const invoke=__TAURI__.core.invoke
interface View {
  digest:string; name:string; sample:boolean; installer?:boolean
  plan:{capacity:number;blocked:string|null;source:{container:number;logical:number;format:string;warning:string;evidence:string}}
}
interface Receipt {manifest?:Record<string,string>;outcome:string;read_back_verified:boolean;error:string|null;operation_id:string;written:number;target_sha256:string;failed_range?:number[]}
interface Step {phase:string;bytes:number;total:number;elapsed:number;rate:number;eta:number|null}
const el=(id:string)=>document.getElementById(id)!
const button=(id:string)=>el(id) as HTMLButtonElement
const size=el("size") as HTMLSelectElement
const usb=el("usb") as HTMLSelectElement
interface Drive {id?:string;model:string;volume?:string;free:number;capacity:number;reason:string}
let drives:Drive[]=[],canUsb=false
const receipt=el("receipt") as HTMLTextAreaElement
const bar=el("bar") as HTMLProgressElement
const units=(n:number)=>n>=1073741824?(n/1073741824).toLocaleString(undefined,{maximumFractionDigits:2})+" GiB":n<1048576?n.toLocaleString()+" B":(n/1048576).toLocaleString(undefined,{maximumFractionDigits:2})+" MiB"
let review:View|undefined,busy=false,selected=false,raw=false,writing=false
function state(label:string,msg:string,detail="",tone=""){
  el("state").textContent=label;el("message").textContent=msg;el("detail").textContent=detail
  el("plan").dataset.state=tone
}
function block(value:boolean){
  busy=value
  for(const k of ["sample","choose","folder","raw","setup","refresh"])button(k).disabled=value
  usb.disabled=value
  size.disabled=value||!!review?.installer
  button("start").disabled=value||!review||!!review.plan.blocked||!size.value
  button("cancel").disabled=!writing&&!review
}
function clean(){
  el("mode").textContent="File-backed mode";el("heading").textContent="Restore an image"
  size.hidden=false;usb.hidden=true;usb.value="";button("refresh").hidden=true;button("folder").hidden=false
  review=undefined;bar.hidden=true;receipt.hidden=true;button("copy").hidden=true
  button("raw").hidden=true;button("setup").hidden=true;button("start").textContent="Write test disk";el("count").textContent=""
}
function reset(){
  clean();selected=false;raw=false;size.value=""
  el("name").textContent="Drop an image here";el("source").textContent="Raw IMG, hybrid ISO or sparse VMDK"
  el("drive").textContent="Choose a test disk";el("target").textContent="A new private file. No hardware writes."
  state("Waiting for an image","Choose a source or try the included 96 MiB sample.");block(false)
}
async function inspect(sample=false,setup=false){
  if(busy)return
  clean();block(true);selected=true
  if(sample){size.value="match";raw=false}
  state("Inspecting image…","Checking the format and computing SHA-256 locally.")
  try{
    const v=await invoke<View>("preview",{sample,raw,setup,capacity:Number(size.value)||null})
    review=v
    const p=v.plan,s=p.source
    el("name").textContent=v.name;el("name").title=v.name
    el("source").textContent=s.format+" · "+units(s.container)+" on disk"
    el("drive").textContent=size.value?"Test disk · "+units(p.capacity):"Choose a test disk"
    el("target").textContent="New private file · 512 B sectors"
    if(v.installer){
      size.value="match";size.hidden=true;el("heading").textContent="Create Windows media"
      await refresh();destination()
      return
    }
    const bytes=s.logical.toLocaleString()
    if(!size.value)state("Select a destination",s.evidence,s.warning)
    else if(p.blocked)state("Write blocked",p.capacity<s.logical?
      "This disk is "+units(s.logical-p.capacity)+" too small. Choose at least "+units(s.logical)+".":p.blocked,
      "The destination has not been created.","bad")
    else{
      state("Restore "+units(s.logical)+" to the test disk","A new file will be filled, written and read back. "+s.warning,
        "Bytes [0, "+bytes+") · "+s.evidence)
    }
  }catch(e){
    el("name").textContent="Image needs attention";el("source").textContent="Inspection stopped"
    button("raw").hidden=!String(e).includes("RAW_REQUIRED")
    button("setup").hidden=setup||!(/INSTALLER|OPTICAL_ONLY|ISO_/.test(String(e)))
    button("folder").hidden=!button("setup").hidden||!button("raw").hidden
    state("Write blocked",String(e),"No disk was changed.","bad")
  }finally{block(false);button("cancel").focus()}
}
button("sample").onclick=()=>inspect(true)
for(const id of ["choose","folder"])button(id).onclick=async()=>{
  if(await invoke<boolean>("choose",{folder:id==="folder"})){raw=false;size.value="";await inspect(false,id==="folder")}
}
async function refresh(){
  const r=await invoke<{usb:boolean;drives:Drive[];interrupted:string[]}>("status")
  canUsb=r.usb;drives=r.drives.filter(d=>d.id)
  el("devices").textContent=[canUsb?"Windows Setup can use dedicated FAT32 USB drives. Raw device writes are disabled.":"This build writes private test files only.",...r.drives.map(d=>(d.volume?d.volume+" · ":"")+d.model+" · "+d.reason)].join("\n")
  if(r.interrupted.length&&!selected)state("Interrupted job","Inspect the receipt before using any output.",r.interrupted.join(", "),"bad")
  usb.replaceChildren(new Option("New FAT32 test file",""))
  for(const d of drives)usb.add(new Option(d.volume+" · "+units(d.free)+" free",d.id))
}
function destination(){
  if(!review?.installer)return
  usb.hidden=!canUsb;button("refresh").hidden=!canUsb
  const d=drives.find(x=>x.id===usb.value),s=review.plan.source
  el("drive").textContent=d?d.volume+" · "+units(d.capacity):"FAT32 test disk"
  el("target").textContent=d?d.model+" · "+units(d.free)+" free":"Private file sized after staging"
  el("mode").textContent=d?"USB · FAT32":"File-backed mode"
  button("start").textContent=d?"Review USB write":"Build Setup test disk"
  review.plan.blocked=d&&d.free<s.logical+64*1048576?"Not enough free space on this volume.":null
  if(review.plan.blocked)state("Write blocked",review.plan.blocked,"Choose a different destination.","bad")
  else if(d)state("Review Windows Setup on "+d.volume,units(s.logical)+" of source files. Existing boot files move to a backup folder. Other files stay in place.","Attachment "+d.id+" · Confirm in the Mac dialog after source checks.")
  else state("Create Windows UEFI media",units(s.logical)+" of source files. "+s.warning,s.evidence+" · Boot untested")
  block(false);button("cancel").focus()
}
usb.onchange=destination
button("refresh").onclick=async()=>{
  block(true);usb.value=""
  try{await refresh();destination()}catch(e){clean();state("Device discovery failed",String(e),"Review the source again.","bad")}finally{block(false)}
}
button("setup").onclick=()=>inspect(false,true)
button("raw").onclick=()=>{raw=true;inspect()}
size.onchange=()=>{if(selected)inspect()}
button("cancel").onclick=()=>{if(writing){button("cancel").disabled=true;invoke("cancel")}else reset()}
button("start").onclick=async()=>{
  if(!review||busy||review.plan.blocked||!size.value)return
  writing=true;block(true);button("cancel").focus()
  state("Checking approval…","Reopening the source and confirming its digest.")
  try{
    const physical=!!review.installer&&!!usb.value
    const r=await invoke<Receipt>("start",{digest:review.digest,target:physical?usb.value:null})
    writing=false;clean()
    if(r.read_back_verified&&r.outcome==="Verified")state("Read-back verified",units(r.written)+" written and checked. Boot untested.",
       r.manifest?Object.keys(r.manifest).length+" FAT32 files checked":"SHA-256 "+r.target_sha256,"ok")
    else state(r.outcome,r.error||"Verification incomplete.",r.failed_range?
       "First mismatch at byte "+r.failed_range[0]+" · Discard the output.":"Check the receipt before retrying.","bad")
    receipt.value=JSON.stringify(r,null,2);button("copy").hidden=false
    if(physical){
      el("mode").textContent="USB · FAT32";el("heading").textContent="Windows media"
      el("target").textContent=r.outcome==="Verified"?"Eject in Finder before unplugging. Boot untested.":"Check receipt "+r.operation_id+" before use."
    }else el("target").textContent=r.operation_id+(r.manifest?" / setup.img":" / disk.img")
  }catch(e){clean();state("Stopped",String(e),"Review the source again.","bad")}
  finally{writing=false;block(false)}
}
button("copy").onclick=()=>{
  receipt.hidden=false;receipt.select()
  if(document.execCommand("copy")){receipt.hidden=true;button("copy").textContent="Copied";setTimeout(()=>button("copy").textContent="Copy receipt",1700)}
}
__TAURI__.event.listen("selected",()=>{raw=false;inspect()})
__TAURI__.event.listen<Step>("progress",({payload:p})=>{
  if(!writing)return
  if(p.phase==="Confirm in the macOS dialog"){
    bar.hidden=true;el("count").textContent=""
    state(p.phase,"Check the destination and the items that will move into the backup folder.","Cancel leaves the drive unchanged.")
    return
  }
  bar.hidden=false;bar.max=p.total;bar.value=p.bytes
  el("count").textContent=Math.floor(100*p.bytes/p.total)+"%"
  state(p.phase,units(p.bytes)+" of "+units(p.total)+" · "+units(p.rate)+"/s",
    p.elapsed.toFixed(1)+" s elapsed"+(p.eta===null?"":" · "+Math.ceil(p.eta)+" s left"))
})
refresh().catch(e=>state("Device discovery failed",String(e),"","bad"))
