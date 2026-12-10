// Equipment geometry uses centimetres. Ground positions still come from the RCS map.
const factoryModels=(()=>{
  const {Cam,Xf,drawBox,drawCyl,drawPrism,rrPlan}=SimuLab;
  const material=(dark,mid,light)=>({dark,mid,light});
  const ivory=material('#93a19d','#d7e2d9','#f5f7ec');
  const steel=material('#637782','#a7bbc3','#e7eff0');
  const dark=material('#161f28','#344756','#597282');
  const glass=material('#284c5e','#5a8c9e','#a5d5db');
  const yellow=material('#926a15','#e0a92e','#f9d967');
  const cyan=material('#135676','#2799c8','#c0f5ff');
  const green=material('#237541','#4ad388','#c4ffd4');
  const red=material('#a13528','#ed5a4b','#ffc1af');
  const purple=material('#594868','#a18aae','#e9dcee');

  const box=(g,xf,x,y,z,w,d,h,mat,options={})=>
    drawBox(g,xf,[x,y,z],[x+w,y+d,z+h],mat,{lw:.7,...options});
  const cylinder=(g,xf,center,axis,radius,length,mat)=>
    drawCyl(g,xf,center,axis,radius,length,mat,{lw:.65,seg:12});

  function tower(g,xf,x,y,base,top){
    const unit=(top-base)/5;
    cylinder(g,xf,[x,y,base+unit], 'z',2.3,unit*2,dark);
    [green,yellow,red].forEach((color,index)=>
      cylinder(g,xf,[x,y,base+(index+2.5)*unit],'z',4.8,unit,color));
  }
  function consoleFace(c){
    c.fillStyle='#192a36';c.fillRect(0,0,43,33);
    c.fillStyle='#70cbec';c.fillRect(5,5,23,15);
    c.fillStyle='#c9f3ff';c.fillRect(8,8,16,2);c.fillRect(8,12,13,2);
    c.fillStyle='#e95746';c.fillRect(33,7,6,6);
    c.fillStyle='#76d996';c.fillRect(7,25,4,4);
    c.fillStyle='#f2be56';c.fillRect(16,25,4,4);
  }
  function robotCell(g,xf){
    // Figure 1. The enclosure height is 260 cm. Footprint follows the photo proportions.
    box(g,xf,-114,-78,0,228,156,9,dark);
    box(g,xf,-111,-75,9,222,150,87,ivory,{py:c=>{
      c.fillStyle='#667673';c.fillRect(10,9,94,69);c.fillRect(116,9,94,69);
      c.fillStyle='#243542';c.fillRect(30,17,55,5);c.fillRect(135,17,55,5);
    }});
    box(g,xf,-111,-73,96,222,8,111,dark);
    box(g,xf,-105,-64,113,196,127,12,steel);
    cylinder(g,xf,[42,-18,134],'z',15,23,yellow);
    const arm=[[42,-18,145],[29,-18,185],[-9,2,204],[-25,24,165]];
    for(let i=1;i<arm.length;i++){
      const a=arm[i-1],b=arm[i],axis=b.map((value,j)=>value-a[j]);
      cylinder(g,xf,a.map((value,j)=>(value+b[j])/2),axis,6,Math.hypot(...axis),yellow);
      cylinder(g,xf,b,'y',8,6,yellow);
    }
    box(g,xf,-45,9,152,46,27,5,steel);
    for(const x of [-111,-37,38,102])box(g,xf,x,67,94,8,8,166,ivory);
    for(const x of [-111,102])box(g,xf,x,-75,95,8,9,165,ivory);
    for(const z of [94,201,251]){
      box(g,xf,-111,66,z,221,9,9,ivory);
      box(g,xf,101,-75,z,9,141,9,ivory);
    }
    box(g,xf,-111,-75,251,221,9,9,ivory);
    box(g,xf,-111,-66,251,9,132,9,ivory);
    box(g,xf,-110,69,109,55,12,52,ivory,{py:consoleFace});
    box(g,xf,103,-46,99,23,114,102,glass,{alpha:.32,lw:.5});
    tower(g,xf,-96,58,203,248);
  }
  function electrical(g,xf){
    // Figure 4. Twin metal cabinets use photo proportions, with 260 cm overall height.
    box(g,xf,-109,-61,0,218,122,9,dark);
    for(const [x,vent] of [[-104,false],[1,true]]){
      box(g,xf,x,-57,9,103,114,223,steel,{py:c=>{
        c.fillStyle='#30424e';c.fillRect(8,69,87,55);
        c.save();c.translate(17,77);c.scale(1.65,1.24);consoleFace(c);c.restore();
        c.fillStyle=vent?'#778a91':'#253846';c.fillRect(11,136,79,72);
        for(let i=0;i<5;i++){
          c.fillStyle=vent?'#53666c':'#9dafb3';c.fillRect(20,143+i*10,62,3);
        }
        c.fillStyle='#eef2ef';c.fillRect(85,155,3,20);
      },px:c=>{
        c.fillStyle='#617885';
        for(let row=0;row<6;row++)c.fillRect(19,38+row*5,23,1.8);
        c.fillRect(95,121,4,60);
      }});
      tower(g,xf,x+38,24,232,260);
    }
    box(g,xf,-113,58,4,108,32,8,steel);
    for(const x of [-106,-20]){
      box(g,xf,x,58,12,5,30,54,steel);
      box(g,xf,x,85,12,5,5,54,steel);
    }
    for(const z of [25,59])box(g,xf,-106,84,z,91,6,5,steel);
  }
  function charger(g,xf){
    // Figure 3. Cabinet 55 × 40 cm, brackets span 69 cm, beacon top 147.6 cm.
    for(const x of [-34.5,26.5])box(g,xf,x,-18,0,8,36,4,steel);
    box(g,xf,-27.5,-20,3.45,55,40,97,ivory,{py:c=>{
      c.fillStyle='#8c9ea7';c.fillRect(2,4,51,1);c.fillRect(3,4,1,65);
      c.fillStyle='#536775';c.fillRect(10,79,35,10);
      c.fillStyle='#c88738';c.fillRect(13,81,29,4);
      c.fillStyle='#566b78';c.fillRect(43,30,2.5,12);
    },px:c=>{
      c.fillStyle='#536775';
      for(let i=0;i<6;i++)c.fillRect(8,16+i*2.6,20,1.1);
    }});
    // Inclined console rises from 100.45 to 108.45 cm.
    const face=[[-27.5,-2,108.45],[27.5,-2,108.45],[27.5,20,100.45],[-27.5,20,100.45]];
    const right=[face[1],face[2],[27.5,-2,100.45]];
    const polygon=(points,fill)=>SimuLab.fillStroke(g,points.map(point=>g.cam.p(xf.p(point))),fill,.7);
    polygon(right,'#9eaba9');
    box(g,xf,-27.5,-20,100.45,55,18,8,ivory);
    polygon(face,'#dce8e1');
    SimuLab.onPlane(g,xf.p([-27.5,-2,108.45]),xf.n([1,0,0]),xf.n([0,1,-8/22]),c=>{
      c.fillStyle='#263d4a';c.fillRect(15,5,25,12);
      c.fillStyle='#9fe6ed';c.fillRect(19,7,17,7);
      c.fillStyle='#de584a';c.fillRect(43,7,6,6);
    });
    tower(g,xf,-17,-12,108.45,147.6);
  }
  function agv(g,xf,{pose='stowed'}={}){
    // Figure 2. Nominal envelope 147.6 × 107.6 × 208.3 cm, with forks stowed.
    for(const x of [-49,49])for(const y of [-43,43])cylinder(g,xf,[x,y,12.7],'y',12.7,13.5,dark);
    drawPrism(g,xf,rrPlan(-73.8,-53.8,73.8,53.8,7),9,27,steel,{lw:.85});
    box(g,xf,-68,-47,25,53,94,125,ivory,{py:consoleFace});
    box(g,xf,-18,-49,28,22,98,172,steel);
    box(g,xf,3,-49,28,8,11,170,dark);
    box(g,xf,3,38,28,8,11,170,dark);
    box(g,xf,3,-49,185,12,98,16,ivory);
    const lift=pose==='lifted'?120:0;
    box(g,xf,9,-39,34+lift,8,78,51,steel,{px:c=>{
      c.fillStyle='#30434c';for(let i=0;i<3;i++)c.fillRect(12,9+i*12,54,4);
    }});
    for(const y of [-30,21]){
      box(g,xf,13,y,31+lift,60,9,8,dark);
      if(pose==='extended'){
        box(g,xf,72,y+.5,32,59,8,6,steel);
        box(g,xf,130,y+1,33,59,7,5,steel);
      }
    }
    if(pose==='lifted'){
      box(g,xf,17,-44,159,68,88,5,steel);
      for(const x of [17,80])for(const y of [-44,39])box(g,xf,x,y,164,5,5,41,steel);
      for(const x of [17,80])box(g,xf,x,-44,200,5,88,5,steel);
      for(const y of [-44,39])box(g,xf,17,y,200,68,5,5,steel);
    }
    for(const y of [-42,34])box(g,xf,65,y,11,7,7,5,cyan);
    tower(g,xf,-11,34,200,208.3);
  }
  function rollerFallback(g,xf){
    // AGV-003 (Roller R1) fallback envelope 104.6 x 104.6 x 182.4 cm before GLB finishes loading.
    drawPrism(g,xf,rrPlan(-52,-52,52,52,7),6,36,steel,{lw:.8});
    box(g,xf,-48,-48,42,96,96,120,ivory,{py:consoleFace});
    box(g,xf,-42,-36,68,84,72,22,dark);
    tower(g,xf,-36,36,162,182);
  }
  const catalog={
    agv:{id:'EQ-001',name:'貨叉式 AGV',dimensions:'長 1.476 m × 寬 1.076 m × 高 2.085 m',
      draw:agv,label:66,detail:'貨叉伸出與頂升載框為展示姿態。示意伸叉每節 0.59 m，示意升降 1.20 m。'},
    roller:{id:'EQ-002',name:'滾筒式 AGV',dimensions:'長 1.046 m × 寬 1.046 m × 高 1.824 m（模型外廓）',
      draw:rollerFallback,label:62,viewer:'/assets/eq002/viewer.mjs',usage:'模型庫展示與 CT-SIM-02',
      detail:'AGV Roller R1。本機預覽可操作移動、門板、滾輪、載具與警示燈。'},
    ovenAgv:{id:'EQ-003',name:'烤箱取放料 AGV',dimensions:'長 1.385 m × 寬 1.076 m × 高 2.272 m（模型外廓）',
      viewer:'/assets/eq003/viewer.mjs',usage:'模型庫展示與雙烤箱模擬',
      detail:'115CT1125。雙烤箱模擬包含 GOL-710、MOL-6AS-A 與 36 片口框，可切換取放料並查看剖面與干涉。',
      simulation:'/assets/eq003/AGV_Oven_Simulab.html'},
    machine:{id:'EQ-005',name:'機台／有護罩設備',dimensions:'高 2.60 m',draw:robotCell,
      stations:['A','C','CUT','PACK'],detail:'依參考照片呈現鋁擠框架、護罩、下櫃與內部機械手臂。寬深採照片比例。'},
    charging:{id:'EQ-006',name:'充電站',dimensions:'本體寬 0.55 m × 深 0.40 m，含燈高 1.476 m',draw:charger,
      stations:['CHG1','CHG2'],detail:'斜面操作台、警示燈與下方充電接點依尺寸圖建模。'},
    electrical:{id:'EQ-008',name:'機電設備',dimensions:'高 2.60 m',draw:electrical,
      stations:['B','CNC','OVEN'],detail:'依參考照片呈現雙櫃、操作面板與側面散熱孔。寬深採照片比例。'},
    carrierFrame:{id:'EQ-010',name:'36 槽深灰鋁框',dimensions:'長 918 mm × 寬 608 mm × 高 590 mm',
      viewer:'/assets/eq010/viewer.mjs',usage:'模型庫展示',
      detail:'共用模型主庫 R2；此為 36 槽鋁框，不更換既有模擬載具。'},
  };
  const cache=new Map();
  let agvViewer=null,agvLoading=null,rollerViewer=null,rollerLoading=null;
  function loadAgv(){
    if(!agvLoading){
      agvLoading=import('/assets/eq001/viewer.mjs')
        .then(module=>module.createEq001Viewer())
        .then(viewer=>{agvViewer=viewer;return true;})
        .catch(error=>{console.warn('EQ-001 GLB:',error);return false;});
    }
    return agvLoading;
  }
  function loadRoller(){
    if(!rollerLoading){
      rollerLoading=import('/assets/eq002/viewer.mjs')
        .then(module=>module.createViewer())
        .then(viewer=>{rollerViewer=viewer;return true;})
        .catch(error=>{console.warn('EQ-002 GLB:',error);return false;});
    }
    return rollerLoading;
  }
  function sprite(kind,yaw=0,preview=false){
    if(kind==='agv'&&agvViewer)return agvViewer.sprite(yaw,preview);
    if(kind==='roller'&&rollerViewer)return rollerViewer.sprite(yaw,preview);
    const key=[kind,yaw,preview].join(':');
    if(cache.has(key))return cache.get(key);
    const width=preview?320:150,height=preview?250:126;
    const anchorX=width/2,anchorY=preview?205:97;
    const canvas=document.createElement('canvas');
    const pixelRatio=preview?2:3;
    canvas.width=width*pixelRatio;canvas.height=height*pixelRatio;
    const ctx=canvas.getContext('2d');
    ctx.scale(pixelRatio,pixelRatio);
    const cam=new Cam(preview?.62:.30,[0,0,0],anchorX,anchorY);
    catalog[kind].draw({ctx,cam,k:pixelRatio,alpha:1},new Xf(0,0,0,yaw));
    const image={href:canvas.toDataURL('image/png'),width,height,anchorX,anchorY};
    cache.set(key,image);
    return image;
  }
  function drawPreview(canvas,kind,{angle,zoom,pose}){
    canvas.dataset.modelSource=kind==='agv'&&agvViewer?'glb':'simulab';
    if(kind==='agv'&&agvViewer){
      agvViewer.drawPreview(canvas,{angle,zoom,pose});
      return;
    }
    const width=760,height=460;
    const k=Math.max(1,Math.min(window.devicePixelRatio||1,2));
    if(canvas.width!==width*k||canvas.height!==height*k){
      canvas.width=width*k;
      canvas.height=height*k;
    }
    const ctx=canvas.getContext('2d');
    ctx.setTransform(k,0,0,k,0,0);
    ctx.clearRect(0,0,width,height);
    const extended=kind==='agv'&&pose==='extended';
    const scale=(kind==='charging'?1.42:1.10)*zoom;
    const z=kind==='charging'?74:125;
    const cam=new Cam(scale,[0,0,z],width/2,height*.52);
    const g={ctx,cam,k,alpha:1};
    const floor=[[-145,-138,-1],[145,-138,-1],[145,138,-1],[-145,138,-1]];
    SimuLab.fillStroke(g,floor.map(point=>cam.p(point)),'#e0eae1',1,'#b7cabc');
    const rotation=angle*Math.PI/180;
    const offset=extended?[-Math.cos(rotation)*35,-Math.sin(rotation)*35]:[0,0];
    catalog[kind].draw(g,new Xf(...offset,0,rotation),{pose});
  }
  return {catalog,sprite,drawPreview,loadAgv,loadRoller};
})();
