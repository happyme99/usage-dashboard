"use strict";
const test=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs");
const vm=require("node:vm");
const source=fs.readFileSync(__dirname+"/molecular-banner.html","utf8").match(/<script>([\s\S]*?)<\/script>/)[1];
function setup(reduced=false) {
  let width=1104;
  const handlers={},attributes={},texts=[];
  let frames=0,cancelled=0;
  const noop=()=>{};
  const context=new Proxy({fillText:(...args)=>texts.push(args),createRadialGradient:()=>({addColorStop:noop})},{get:(target,key)=>key in target?target[key]:noop});
  const canvas={getContext:()=>context,getBoundingClientRect:()=>({width,height:width*258/1104})};
  const button={setAttribute:(key,value)=>{attributes[key]=value;},addEventListener:(key,fn)=>{handlers[key]=fn;}};
  const document={hidden:false,getElementById:id=>id==="molecule"?canvas:button,addEventListener:(key,fn)=>{handlers[key]=fn;}};
  const media={matches:reduced,addEventListener:(key,fn)=>{handlers.media=fn;}};
  const sandbox=vm.createContext({console,document,window:{addEventListener:noop},devicePixelRatio:2,matchMedia:()=>media,
    ResizeObserver:class{observe(){}},requestAnimationFrame:()=>++frames,cancelAnimationFrame:()=>cancelled++});
  vm.runInContext(source,sandbox);
  return {run:code=>vm.runInContext(code,sandbox),canvas,button,document,attributes,handlers,texts,
    setWidth:value=>{width=value;},frames:()=>frames,cancelled:()=>cancelled};
}
test("eight-second loop returns exactly to its start and sequences binding",()=>{
  const app=setup();
  assert.equal(app.run("JSON.stringify(stateAt(0))"),app.run("JSON.stringify(stateAt(8))"));
  assert.equal(app.run("stateAt(0).travel"),0);
  assert.equal(app.run("stateAt(2.5).label"),"APPROACH");
  assert.equal(app.run("stateAt(4.3).travel"),1);
  assert.equal(app.run("stateAt(4.3).contact"),1);
  assert.equal(app.run("stateAt(6).label"),"RELEASE");
  assert.equal(app.run("stateAt(7.9).travel"),0);
  assert.ok(app.run("Math.abs(stateAt(8-1e-5).travel-stateAt(0).travel)")<1e-6);
  assert.ok(app.run("stateAt(.515*8).pulse")>.9);
  assert.ok(app.run("stateAt(.60*8).pulse")>.6);
  for(const seconds of [0,1.2,2.5,3.44,4.12,4.8,5.36,6.5,7.9,8]) {
    app.run(`draw(${seconds})`);
    assert.equal(app.run("protein.every(point=>point.screen.every(Number.isFinite))"),true);
  }
});
test("responsive backing store, pause, visibility, and reduced motion",()=>{
  const app=setup();
  assert.equal(app.canvas.width,2208);assert.equal(app.canvas.height,516);
  app.setWidth(552);app.run("resize()");
  assert.equal(app.canvas.width,1104);assert.equal(app.canvas.height,258);
  app.handlers.click();assert.equal(app.attributes["aria-pressed"],"true");
  const count=app.frames();app.run("frame(1000)");assert.equal(app.frames(),count);
  app.handlers.click();assert.equal(app.attributes["aria-pressed"],"false");
  app.document.hidden=true;app.handlers.visibilitychange();assert.ok(app.cancelled()>0);
  const reduced=setup(true);
  assert.equal(reduced.frames(),0);assert.equal(reduced.button.textContent,"Play");
  reduced.handlers.click();assert.equal(reduced.button.textContent,"Pause");assert.ok(reduced.frames()>0);
});

test("reference layout uses a tall twisted dot column and binding labels",()=>{
  const app=setup();
  const shape=app.run(`(() => {
    const xs=protein.map(p=>p.position[0]),ys=protein.map(p=>p.position[1]);
    return {width:Math.max(...xs)-Math.min(...xs),height:Math.max(...ys)-Math.min(...ys)};
  })()`);
  assert.ok(shape.width>100 && shape.width<140);
  assert.equal(shape.height,190);
  assert.ok(shape.height>shape.width*1.5);
  assert.ok(app.texts.some(([label,x,y])=>label==="MOLECULAR BINDING"&&x===25&&y===20));
  assert.ok(app.texts.some(([label,x,y])=>label==="PROTEIN"&&x===26&&y===42));
  assert.ok(app.texts.some(([label,x,y])=>label==="MOLECULE"&&x===808&&y===42));
});

test("live rotation continues after one binding cycle and uses depth lighting",()=>{
  const app=setup();
  assert.equal(app.run("protein.every(p=>Math.abs(Math.hypot(...p.normal)-1)<1e-10)"),true);
  app.run("draw(.12345)");
  const first=app.run("JSON.stringify(protein.map(p=>p.screen))");
  app.run("draw(8.12345)");
  assert.notEqual(app.run("JSON.stringify(protein.map(p=>p.screen))"),first);
  assert.ok(app.texts.some(([label])=>label==="LIVE 3D"));
});
