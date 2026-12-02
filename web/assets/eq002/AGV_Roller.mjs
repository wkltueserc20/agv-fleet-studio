import {GLTFLoader} from '/assets/eq001/eq001-three.mjs';
const statuses = new Set(['IDLE','MOVING','ROTATING','DOCKING','LOADING','UNLOADING','LOADED','EMPTY','CHARGING','ALARM']);
const clamp = x => Math.max(0,Math.min(1,x));
const prototypes = new Map();
export async function loadAGV(url = new URL('./AGV_Roller_Web.glb',import.meta.url), config = new URL('./AGV_Roller_Config.json',import.meta.url)) {
  const key = String(url);
  if (!prototypes.has(key)) {
    prototypes.set(key,new GLTFLoader().loadAsync(key).then(g=>g.scene).catch(e=>{prototypes.delete(key);throw e;}));
  }
  const [scene,cfg]=await Promise.all([prototypes.get(key),typeof config==='object' && !(config instanceof URL)?config:fetch(config).then(r=>{if(!r.ok) throw Error(r.statusText);return r.json();})]);
  return new RollerAGV(scene,cfg);
}
export class RollerAGV {
  constructor(template,config) {
    this.config=config;
    this.object=template.clone(true);
    this.byName=new Map();
    this.object.traverse(n=>this.byName.set(n.name,n));
    this.wheels=['FL','FR','RL','RR'].map(k=>this.node('Wheel_'+k));
    this.rollers=[...this.byName.values()].filter(n=>/^Roller_\d+$/.test(n.name));
    this.lenses=['Beacon_Lens','Beacon_Cap'].map(name=>this.node(name));
    for(const lens of this.lenses) lens.material=lens.material.clone();
    this.carrier=null;this.reset();
  }
  node(name){const obj=this.byName.get(name);if(!obj) throw Error('Missing AGV node '+name);return obj;}
  setPosition(x,y,z=0){this.object.position.set(x/1000,z/1000,-y/1000);}
  setHeading(radians){this.object.rotation.y=radians;}
  setWheelSpeed(fl,fr,rl,rr){this.wheelSpeed=[fl,fr,rl,rr];}
  setDriveVelocity(vx,vy,yawRate){
    const k=this.config.half_track_mm+this.config.half_wheelbase_mm,r=this.config.wheel_radius_mm;
    this.setWheelSpeed((vx-vy-k*yawRate)/r,(vx+vy+k*yawRate)/r,(vx+vy-k*yawRate)/r,(vx-vy+k*yawRate)/r);
  }
  setConveyorSpeed(mmPerSec){if(!Number.isFinite(mmPerSec)||mmPerSec<0)throw RangeError('Speed in mm/s must be nonnegative');this.speed=mmPerSec;}
  setConveyorDirection(sign){if(sign<0&&!this.config.simulation.bidirectional)throw Error('Reverse transport disabled');this.direction=Math.sign(sign);}
  setRollerSpeed(radPerSec=null){this.rollerSpeed=radPerSec;}
  setDoorOpen(progress,side='both'){
    for(const name of ['Door_Left','Door_Right']){
      if(side!=='both'&&name!==side)continue;
      const range=this.config.joints[name].range_rad;
      this.node(name).rotation.y=clamp(progress)*(range[0]||range[1]);
    }
  }
  setTransferDoorOpen(progress,port='both',mode=this.config.simulation.transfer_mode){
    for(const name of ['Transfer_Door','Rear_Transfer_Door']){
      if(port!=='both'&&name!==port)continue;
      const node=this.node(name), p=clamp(progress);
      const [x,y,z]=this.config.joints[name].pivot_mm;
      node.position.set(x/1000,z/1000,-y/1000);node.visible=true;
      if(mode==='removable')node.visible=p<1;
      else if(mode==='slide')node.position.z-=p*(this.config.references.LEFT_REFERENCE.mm[1]*2/1000);
      else throw Error('Unknown transfer panel mode');
    }
  }
  setLoaded(value){this.loaded=Boolean(value);}
  attachCarrier(carrier){
    if(!carrier?.isObject3D)throw TypeError('Three.js Object3D required');
    if(this.carrier&&this.carrier!==carrier)this.detachCarrier();
    this.releaseParent=carrier.parent;this.node('LOAD_CENTER').attach(carrier);this.carrier=carrier;this.setLoaded(true);
  }
  detachCarrier(parent=this.releaseParent||this.object.parent){
    const item=this.carrier;if(!item)return null;
    if(parent)parent.attach(item);else {item.updateWorldMatrix(true,false);const world=item.matrixWorld.clone();item.removeFromParent();world.decompose(item.position,item.quaternion,item.scale);}
    this.carrier=null;this.destination=null;this.releaseParent=null;this.setLoaded(false);return item;
  }
  moveCarrierTo(xMM){
    if(!this.carrier)throw Error('Attach carrier first');
    const dx=xMM/1000-this.carrier.position.x;
    this.setConveyorDirection(Math.sign(dx));this.destination=xMM/1000;
  }
  setWarningLight(state){this.warning=state;this.paintLight();}
  paintLight(){
    const on=this.warning===true||this.warning==='on'||(this.warning==='blink'&&Math.floor(this.time*3)%2===0);
    for(const lens of this.lenses){lens.material.emissive.setHex(this.status==='ALARM'?0xf42613:0xffaa21);lens.material.emissiveIntensity=on?1.4:0;}
  }
  setAGVStatus(status){if(!statuses.has(status))throw RangeError(status);this.status=status;this.setWarningLight(status==='ALARM'?'blink':status==='CHARGING');}
  update(dt){
    if(!Number.isFinite(dt)||dt<0)throw RangeError('deltaTime in seconds');
    this.time+=dt;
    this.wheels.forEach((w,i)=>w.rotation.z-=this.wheelSpeed[i]*dt);
    const omega=this.rollerSpeed??this.speed/this.config.roller_radius_mm;
    for(const roller of this.rollers)roller.rotation.z-=omega*this.direction*dt;
    if(this.carrier&&this.destination!==null&&this.direction){
      const item=this.carrier, dx=this.destination-item.position.x, step=this.speed*this.direction*dt/1000;
      if(dx*step>=0 && Math.abs(dx)<=Math.abs(step)){
        item.position.x=this.destination;this.direction=0;this.destination=null;
      }else item.position.x+=step;
    }
    this.paintLight();
  }
  reset(){
    if(this.carrier)this.detachCarrier();
    this.time=0;this.destination=null;this.setPosition(0,0,0);this.setHeading(0);this.setWheelSpeed(0,0,0,0);
    for(const part of [...this.wheels,...this.rollers])part.rotation.z=0;
    this.setConveyorSpeed(this.config.simulation.belt_mm_s);this.setRollerSpeed(this.config.simulation.roller_rad_s);
    this.setConveyorDirection(0);this.setDoorOpen(0);this.setTransferDoorOpen(0);this.setLoaded(false);this.setAGVStatus('IDLE');
  }
}
