// Exercise the exact embedded toolbar against a small inert DOM fixture.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { test } from 'node:test';
import vm from 'node:vm';

const template = readFileSync(new URL('../src/toolbar.html', import.meta.url), 'utf8');

function boot() {
  const capability = randomBytes(32).toString('hex');
  const html = template.replaceAll('__LUX_NONCE__', capability);
  const elements = new Map();
  const messages = [];
  const timers = [];
  function element() {
    return {
      children: [], dataset: {}, classList: { toggle() {} },
      append(...nodes) { this.children.push(...nodes); },
      replaceChildren(...nodes) { this.children = nodes; },
      prepend(...nodes) { this.children.unshift(...nodes); },
      get firstChild() { return this.children[0]; },
      select() {}, blur() {}, scrollIntoView() {},
    };
  }
  function get(id) {
    if (!elements.has(id)) elements.set(id, element());
    return elements.get(id);
  }
  const document = {
    documentElement: element(), currentScript: { nonce: capability },
    forms: [{elements:[get('addr')]}], getElementById: get, addEventListener() {},
    querySelectorAll: () => [], querySelector: get, createElement: element,
  };
  const ctx = vm.createContext({document,URL,ipc:{postMessage: m=>messages.push(m)},
    setInterval(f){timers.push(f);} });
  ctx.window=ctx;
  const scripts=[...html.matchAll(/<script nonce="([a-f0-9]+)">([\s\S]*?)<\/script>/g)];
  assert.equal(scripts.length,1);
  assert.equal(scripts[0][1],capability);
  assert.ok(html.includes("script-src 'nonce-"+capability+"'"));
  assert.ok(html.includes("frame-src 'none'"));
  assert.ok(!html.includes("'unsafe-inline'"));
  vm.runInContext(scripts[0][2],ctx);
  return {ctx,capability,messages,get,document,tick:()=>timers.forEach(f=>f())};
}

test('toolbar authenticates commands in order without changing URL arguments',()=>{
  const {capability:key,document,get,messages,ctx}=boot();
  assert.equal(ctx.capability,undefined);
  get('add').onclick();
  get('addr').value='https://example.org:8080/path?q=a:b';
  document.forms[0].onsubmit({preventDefault(){}});
  get('theme').onclick();
  assert.deepEqual(messages,[
    key+':1:ready',key+':2:new',key+':3:go https://example.org:8080/path?q=a:b',key+':4:theme',
  ]);
});

test('polling continues off-panel only until live operations finish',()=>{
  const {ctx,messages,capability:key,tick}=boot();
  tick();
  ctx.pollResult(true,[]);
  tick();
  ctx.pollResult(false,[]);
  tick();
  assert.deepEqual(messages,[key+':1:ready',key+':2:poll']);
});

test('tab titles and bookmarks are plain labels, never commands on render',()=>{
  const {ctx,get,messages,capability:key}=boot();
  const url='https://example.org/path?label=<b>test</b>';
  ctx.render({url,home:false,panel:false,running:false,dark:true,books:[url],tabs:['',url],
              count:0,filters:'test',active:1,blocked:0});
  assert.equal(messages.length,1);
  const tabs=get('tabs').children;
  assert.equal(tabs[1].children[0].textContent,'example.org');
  tabs[1].children[1].onclick();
  assert.equal(messages[1],key+':2:close 1');
});

test('a fully received download offers review instead of pause',()=>{
  const {ctx,get,document,messages,capability:key}=boot();
  const row=document.createElement();
  get('file7').children=[document.createElement(),document.createElement(),document.createElement(),row];
  const item={id:7,name:'setup.exe',path:'setup.exe',bytes:5,total:10,status:'Downloading'};
  const labels=()=>row.children.slice(1).map(b=>b.textContent);
  ctx.transfers([item]);
  assert.deepEqual(labels(),['Pause','Cancel']);
  ctx.transfers([{...item,bytes:10,status:'Received'}]);
  assert.deepEqual(labels(),['Review','Cancel']);
  assert.match(row.firstChild.textContent,/may need your approval/);
  row.children[1].onclick();
  assert.equal(messages.at(-1),key+':2:review 7');
});
