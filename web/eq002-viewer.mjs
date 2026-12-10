import {
  Scene, OrthographicCamera, WebGLRenderer, HemisphereLight, DirectionalLight,
  Mesh, PlaneGeometry, MeshBasicMaterial, BoxGeometry,
} from '/assets/eq001/eq001-three.mjs';
import {loadAGV} from './AGV_Roller.mjs';

const movement={
  front:[250,0,0], back:[-250,0,0], left:[0,250,0], right:[0,-250,0],
  frontLeft:[180,180,0], frontRight:[180,-180,0], ccw:[0,0,.6], cw:[0,0,-.6],
};

export async function createViewer(){
  const agv=await loadAGV();
  const scene=new Scene();
  const stage=new Scene();
  const floor=new Mesh(new PlaneGeometry(2.85,2.85),new MeshBasicMaterial({color:0xe1eae2}));
  floor.rotation.x=-Math.PI/2;
  floor.position.y=-.003;
  const light=new DirectionalLight(0xfff7e6,2.35);
  light.position.set(-3,6,4);
  stage.add(agv.object,floor);
  scene.add(stage,light,new HemisphereLight(0xfbfcff,0x88988e,2.4));
  const [length,width,height]=agv.config.simulation.carrier_mm.map(mm=>mm/1000);
  const carrier=new Mesh(new BoxGeometry(length,height,width),new MeshBasicMaterial({color:0x307e81}));
  const trim=new Mesh(new BoxGeometry(length+.008,.024,width+.008),new MeshBasicMaterial({color:0x233f43}));
  trim.position.y=height/2-.012;
  carrier.add(trim);
  stage.add(carrier);
  carrier.visible=false;
  let x=0,y=0,heading=0,drive=null,driveTime=0,door=0,doorGoal=0,transfer=null;
  let status='待命';

  function stop(){
    drive=null;
    agv.setDriveVelocity(0,0,0);
    agv.setConveyorDirection(0);
    agv.destination=null;
    transfer=null;
  }

  function feed(out){
    if(out&&!agv.carrier){status='請先執行載具入料';return;}
    if(!out&&agv.carrier&&!carrierBetween()){status='載具已在車內';return;}
    stop();
    agv.setAGVStatus(out?'UNLOADING':'LOADING');
    agv.setTransferDoorOpen(1);
    if(!agv.carrier){
      agv.node('LOAD_CENTER').add(carrier);
      carrier.position.set(-.8,height/2,0);
      carrier.rotation.set(0,0,0);
      stage.attach(carrier);
      carrier.visible=true;
      agv.attachCarrier(carrier);
    }
    transfer=out?'out':'in';
    agv.moveCarrierTo(out?800:0);
    status=out?'載具出料中':'載具入料中';
  }

  const actions={
    open:()=>{doorGoal=1;},
    close:()=>{doorGoal=0;},
    port:()=>agv.setTransferDoorOpen(1),
    cover:()=>{if(!transfer&&!carrierBetween())agv.setTransferDoorOpen(0);},
    load:()=>feed(false),
    unload:()=>feed(true),
    forward:()=>spin(1),
    reverse:()=>spin(-1),
    stop:()=>{stop();doorGoal=door;agv.setAGVStatus('IDLE');status='已停止';},
    alarm:()=>{stop();doorGoal=door;agv.setAGVStatus('ALARM');status='異常警示';},
    reset:()=>{
      stop();
      agv.reset();
      x=y=heading=door=doorGoal=0;
      carrier.visible=false;
      status='待命';
    },
  };

  function carrierBetween(){
    return Boolean(agv.carrier&&Math.abs(carrier.position.x)>1e-6);
  }

  function spin(direction){
    if(transfer)return;
    stop();
    agv.setAGVStatus('IDLE');
    agv.setConveyorDirection(direction);
    status=direction>0?'滾輪正轉':'滾輪反轉';
  }

  function command(action){
    if(actions[action]){
      actions[action]();
    }else if(!transfer&&!carrierBetween()&&movement[action]){
      const velocity=movement[action];
      drive=velocity;
      driveTime=1;
      agv.setConveyorDirection(0);
      agv.setDriveVelocity(...velocity);
      agv.setAGVStatus(velocity[2]?'ROTATING':'MOVING');
      status=velocity[2]?'車體旋轉中':'車體移動中';
    }
  }

  function update(dt){
    if(drive){
      const step=Math.min(dt,driveTime);
      const [vx,vy,yaw]=drive;
      const nextX=x+(vx*Math.cos(heading)-vy*Math.sin(heading))*step;
      const nextY=y+(vx*Math.sin(heading)+vy*Math.cos(heading))*step;
      if(Math.hypot(nextX,nextY)<=650){x=nextX;y=nextY;}
      else driveTime=step;
      heading+=yaw*step;
      agv.setPosition(x,y);
      agv.setHeading(heading);
      driveTime-=step;
      if(driveTime<=0){
        drive=null;
        agv.setDriveVelocity(0,0,0);
        agv.setAGVStatus('IDLE');
        status='車體已停';
      }
    }
    if(door!==doorGoal){
      const remaining=doorGoal-door;
      const step=dt*2.3;
      door=Math.abs(remaining)<=step?doorGoal:door+Math.sign(remaining)*step;
      agv.setDoorOpen(door);
    }
    agv.update(dt);
    if(transfer&&agv.destination===null){
      if(transfer==='out')agv.detachCarrier(stage);
      status=transfer==='out'?'出料完成':'入料完成';
      agv.setAGVStatus(transfer==='out'?'EMPTY':'LOADED');
      transfer=null;
    }
  }

  function isAnimating(){
    return Boolean(drive||transfer||agv.direction||agv.status==='ALARM'||door!==doorGoal);
  }

  const camera=new OrthographicCamera(-1,1,1,-1,.01,30);
  camera.position.set(4.5,4.2,4.5);
  camera.lookAt(0,.78,0);
  const renderer=new WebGLRenderer({alpha:true,antialias:true});

  function drawPreview(canvas,{angle,zoom}){
    const width=760,height=460;
    const ratio=Math.max(1,Math.min(window.devicePixelRatio||1,2));
    const scale=100*zoom;
    camera.left=-width/2/scale;
    camera.right=width/2/scale;
    camera.top=height/2/scale;
    camera.bottom=-height/2/scale;
    camera.updateProjectionMatrix();
    stage.rotation.y=angle*Math.PI/180;
    if(renderer.getPixelRatio()!==ratio)renderer.setPixelRatio(ratio);
    const frame=renderer.domElement;
    if(frame.width!==Math.floor(width*ratio)||frame.height!==Math.floor(height*ratio)){
      renderer.setSize(width,height,false);
    }
    renderer.render(scene,camera);
    if(canvas.width!==frame.width||canvas.height!==frame.height){
      canvas.width=frame.width;
      canvas.height=frame.height;
    }
    const ctx=canvas.getContext('2d');
    ctx.setTransform(1,0,0,1,0,0);
    ctx.clearRect(0,0,canvas.width,canvas.height);
    ctx.drawImage(frame,0,0);
  }

  const sprites=new Map();
  function sprite(yaw=0,preview=false){
    const key=[yaw,preview].join(':');
    if(sprites.has(key))return sprites.get(key);
    const width=preview?320:150,height=preview?250:126;
    const anchorX=width/2,anchorY=preview?205:97;
    const scale=preview?63:30;
    const prevFloor=floor.visible;
    floor.visible=preview;
    camera.position.set(4.5,3.65,4.5);
    camera.lookAt(0,0,0);
    camera.left=-anchorX/scale;
    camera.right=(width-anchorX)/scale;
    camera.top=anchorY/scale;
    camera.bottom=(anchorY-height)/scale;
    camera.updateProjectionMatrix();
    stage.rotation.y=-yaw;
    renderer.setPixelRatio(preview?2:3);
    renderer.setSize(width,height,false);
    renderer.render(scene,camera);
    const canvas=document.createElement('canvas');
    canvas.width=renderer.domElement.width;
    canvas.height=renderer.domElement.height;
    canvas.getContext('2d').drawImage(renderer.domElement,0,0);
    floor.visible=prevFloor;
    camera.position.set(4.5,4.2,4.5);
    camera.lookAt(0,.78,0);
    const image={href:canvas.toDataURL('image/png'),width,height,anchorX,anchorY,source:'glb'};
    sprites.set(key,image);
    return image;
  }

  return {drawPreview,sprite,command,update,isAnimating,get status(){return status;}};
}
