import {
  Scene, OrthographicCamera, WebGLRenderer, Vector3, HemisphereLight,
  DirectionalLight, Mesh, PlaneGeometry, MeshBasicMaterial, GLTFLoader,
} from './eq001-three.mjs';
import {bindCarrier} from './AGV_SIMULAB.mjs';

export async function createEq001Viewer(){
  const loader=new GLTFLoader();
  const [agv,load]=await Promise.all([
    loader.loadAsync('/assets/eq001/AGV_Forklift_Web.glb'),
    loader.loadAsync('/assets/eq001/AGV_Carrier.glb'),
  ]);
  const scene=new Scene();
  scene.add(agv.scene,load.scene);
  scene.updateMatrixWorld(true);
  const {root,carrier,attach}=bindCarrier(agv,load,scene);
  const joint=name=>{
    const node=root.getObjectByName(name);
    if(!node)throw new Error('Missing EQ-001 joint: '+name);
    return {node,base:node.position.clone()};
  };
  const lift=joint('Lift_Carriage');
  const stage1=joint('Fork_Stage_01');
  const stage2=joint('Fork_Stage_02');
  attach();
  const floor=new Mesh(new PlaneGeometry(3.2,3),new MeshBasicMaterial({color:0xe1eae2}));
  floor.rotation.x=-Math.PI/2;
  floor.position.y=-.003;
  scene.add(floor,new HemisphereLight(0xfbfcff,0x88988e,2.4));
  const key=new DirectionalLight(0xfff7e6,2.35);
  key.position.set(-3,6,3);
  scene.add(key);
  const renderer=new WebGLRenderer({alpha:true,antialias:true});
  const camera=new OrthographicCamera(-1,1,1,-1,.01,30);
  const cameraOffset=new Vector3(4.5,3.65,4.5);
  const target=new Vector3();
  const sprites=new Map();
  let renderSize='';

  function render({width,height,resolution,originX,originY,scale,centerY,yaw,pose,platform}){
    root.rotation.y=yaw;
    lift.node.position.y=lift.base.y+(pose==='lifted'?1.2:0);
    const extension=pose==='extended'?.59:0;
    stage1.node.position.x=stage1.base.x+extension;
    stage2.node.position.x=stage2.base.x+extension;
    carrier.visible=pose==='lifted';
    floor.visible=platform;
    target.set(Math.cos(yaw)*extension*.6,centerY,-Math.sin(yaw)*extension*.6);
    camera.position.copy(target).add(cameraOffset);
    camera.lookAt(target);
    camera.left=-originX/scale;
    camera.right=(width-originX)/scale;
    camera.top=originY/scale;
    camera.bottom=(originY-height)/scale;
    camera.updateProjectionMatrix();
    const size=[width,height,resolution].join(':');
    if(size!==renderSize){
      renderer.setPixelRatio(resolution);
      renderer.setSize(width,height,false);
      renderSize=size;
    }
    renderer.render(scene,camera);
    return renderer.domElement;
  }

  function drawPreview(canvas,{angle,zoom,pose}){
    const width=760,height=460,resolution=Math.max(1,Math.min(window.devicePixelRatio||1,2));
    const frame=render({
      width,height,resolution,originX:width/2,originY:height*.52,scale:111*zoom,
      centerY:1.12,yaw:angle*Math.PI/180,pose,platform:true,
    });
    canvas.width=frame.width;
    canvas.height=frame.height;
    canvas.getContext('2d').drawImage(frame,0,0);
  }

  function sprite(yaw,preview){
    const key=[yaw,preview].join(':');
    if(sprites.has(key))return sprites.get(key);
    const width=preview?320:150,height=preview?250:126;
    const anchorX=width/2,anchorY=preview?205:97;
    const frame=render({
      width,height,resolution:preview?2:3,originX:anchorX,originY:anchorY,
      scale:preview?63:30,centerY:0,yaw:-yaw,pose:'stowed',platform:false,
    });
    // Copy immediately while the WebGL frame is still available.
    const canvas=document.createElement('canvas');
    canvas.width=frame.width;
    canvas.height=frame.height;
    canvas.getContext('2d').drawImage(frame,0,0);
    const image={href:canvas.toDataURL('image/png'),width,height,anchorX,anchorY,source:'glb'};
    sprites.set(key,image);
    return image;
  }

  return {drawPreview,sprite};
}
