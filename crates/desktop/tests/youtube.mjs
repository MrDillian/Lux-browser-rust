// Run with node --test crates/desktop/tests/youtube.mjs. No site or account needed.
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
const script=readFileSync(new URL('../src/youtube.js',import.meta.url),'utf8');
function page(origin){
  const sheets=[];
  const location=new URL(origin);
  const window={};
  class Response {
    constructor(url, body){this.url=url; this.body=body;}
    async json(){return this.body;}
  }
  const document={documentElement:{append:s=>sheets.push(s.textContent)},createElement:()=>({})};
  vm.runInNewContext(script,{window,location,Response,document,URL});
  return {window,Response,sheets};
}
const data=()=>({videoDetails:{videoId:'test'},playabilityStatus:{status:'OK'},adSlots:[1],adPlacements:[2],playerAds:[3],streamingData:{formats:[1]},captions:{}});
test('only allowlisted HTTPS origins receive page changes',()=>{
  for(const origin of ['https://youtube.com.example.org','http://youtube.com','https://example.org']){
    const {window,sheets}=page(origin);
    window.ytInitialPlayerResponse=data();
    assert.deepEqual(window.ytInitialPlayerResponse,data());
    assert.equal(sheets.length,0);
  }
});
test('separate player metadata removed while preserving stream and captions',async()=>{
  const origin='https://www.youtube.com';
  const {window,sheets,Response}=page(origin);
  assert.match(sheets[0],/ytd-ad-slot-renderer/);
  window.ytInitialPlayerResponse=data();
  const expected=data();
  delete expected.adSlots;delete expected.adPlacements;delete expected.playerAds;
  assert.deepEqual(window.ytInitialPlayerResponse,expected);
  assert.deepEqual(await new Response(origin+'/youtubei/v1/player?test',data()).json(),expected);
  for(const url of [origin+'/youtubei/v1/next','https://example.org/youtubei/v1/player']){
    assert.deepEqual(await new Response(url,data()).json(),data());
  }
  const error={...data(),playabilityStatus:{status:'ERROR'}};
  const copy=structuredClone(error);
  window.ytInitialPlayerResponse=error;
  assert.deepEqual(window.ytInitialPlayerResponse,copy);
});
