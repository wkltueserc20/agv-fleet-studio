import {
  Scene, OrthographicCamera, WebGLRenderer, HemisphereLight, DirectionalLight,
  Mesh, PlaneGeometry, MeshBasicMaterial, GLTFLoader,
} from '/assets/eq001/eq001-three.mjs';
import {AnimationMixer,LoopOnce} from './animation.mjs';

export async function createViewer(){
  const {scene:model,animations}=await new GLTFLoader().loadAsync('/assets/eq003/AGV_115CT1125_Web.glb');
  const mixer=new AnimationMixer(model);
  const scene=new Scene();
  const floor=new Mesh(new PlaneGeometry(4.2,4.2),new MeshBasicMaterial({color:0xe9eae9}));
  floor.rotation.x=-Math.PI/2;
  floor.position.y=-.003;
  const key=new DirectionalLight(0xfff7eb,2.35);
  key.position.set(-3,6,4);
  scene.add(model,floor,key,new HemisphereLight(0xfbfcff,0x88988e,2.4));

  const camera=new OrthographicCamera(-1,1,1,-1,.01,30);
  camera.position.set(4.5,4.1,4.5);
  camera.lookAt(0,1.08,0);
  const renderer=new WebGLRenderer({alpha:true,antialias:true});
  const width=760,height=460;
  let action=null;
  renderer.setPixelRatio(Math.max(1,Math.min(window.devicePixelRatio||1,2)));
  renderer.setSize(width,height,false);

  return {
    clips:animations.map(clip=>clip.name),
    play(name){
      const clip=animations.find(item=>item.name===name);
      if(!clip)return;
      mixer.stopAllAction();
      action=mixer.clipAction(clip);
      action.reset().setLoop(LoopOnce,1);
      action.clampWhenFinished=true;
      action.play();
      mixer.update(0);
    },
    reset(){
      mixer.stopAllAction();
      action=null;
    },
    update(seconds){mixer.update(seconds);},
    isAnimating(){return action?.isRunning()??false;},
    get hasPlayed(){return action!==null;},
    drawPreview(canvas,{angle,zoom}){
      const scale=108*zoom;
      camera.left=-width/2/scale;
      camera.right=width/2/scale;
      camera.top=height/2/scale;
      camera.bottom=-height/2/scale;
      camera.updateProjectionMatrix();
      model.rotation.y=angle*Math.PI/180;
      renderer.render(scene,camera);
      const frame=renderer.domElement;
      if(canvas.width!==frame.width||canvas.height!==frame.height){
        canvas.width=frame.width;
        canvas.height=frame.height;
      }
      const context=canvas.getContext('2d');
      context.resetTransform();
      context.clearRect(0,0,canvas.width,canvas.height);
      context.drawImage(frame,0,0);
    },
  };
}
