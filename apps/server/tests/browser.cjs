// Optional smoke test. Uses only synthetic pictures, an ephemeral browser profile and a loopback service.
'use strict';
const { chromium } = require('playwright-core');
const fs = require('node:fs');
const os = require('node:os');
const { spawn, spawnSync } = require('node:child_process');
const net = require('node:net');
const path = require('node:path');
const assert = require('node:assert/strict');
const { once } = require('node:events');
const { randomUUID, createHash } = require('node:crypto');

const password = randomUUID();
const executable = path.resolve(process.argv[2]);
const artifacts = process.env.TEST_SCREENSHOTS;
const name = 'morgan';
const delay = ms => new Promise(resolve => setTimeout(resolve,ms));
const errors = [];

async function snapshot(page,label) {
  if (artifacts) await page.screenshot({path:path.join(artifacts,label+'.png')});
}
async function synthetic(page,n) {
  return Buffer.from(await page.evaluate(i => {
    const canvas = document.createElement('canvas');
    canvas.width = 800;
    canvas.height = 500;
    const c = canvas.getContext('2d');
    const [bg,ink] = [['#172930','#75ebc3'],['#e1dbff','#5140a0'],['#f5d7c7','#813a19']][i];
    c.fillStyle = bg;
    c.fillRect(0,0,800,500);
    c.fillStyle = ink;
    c.font = '600 30px sans-serif';
    c.fillText(['Active projects','Weekly review','Studio bookings'][i],52,74);
    c.font = '24px sans-serif';
    c.fillText('Mon            Tue            Wed            Thu            Fri             Sat',50,446);
    c.fillStyle = ink;
    for (let x=0;x<6;x++) {
      const h = 75 + (x*89 + i*57) % 204;
      c.beginPath();
      c.roundRect(56+x*120,395-h,64,h,8);
      c.fill();
    }
    return canvas.toDataURL('image/png').split(',')[1];
  },n),'base64');
}
const by = (page,text) => page.getByRole('button',{name:text,exact:true}).first();
async function share(page,index,guest=false) {
  const files = page.waitForEvent('filechooser');
  await by(page,guest?'Share without an account':'Share PNG').click();
  const unshared = Buffer.from('local-only-metadata');
  const buffer = Buffer.concat([await synthetic(page,index),unshared]);
  await (await files).setFiles({name:'sample.png',mimeType:'image/png',buffer});
  await page.evaluate(()=>{ window.cleanUpload = null; });
  await by(page,'Create link').click();
  const link = await page.getByLabel('Anyone with this link can view').inputValue();
  assert.equal(await page.evaluate(()=>window.cleanUpload),true);
  assert.match(link,/^http:\/\/127\.0\.0\.1:\d+\/s\/[0-9a-f]{32}$/);
  return link;
}
async function smoke(origin,browser) {
  const open = async () => {
    const page = await browser.newPage({viewport:{width:1366,height:840}});
    page.setDefaultTimeout(7500);
    page.on('pageerror', e => errors.push(e.message));
    page.on('console',msg=>{
      if(msg.type()==='error' && !/status of (401|404)/.test(msg.text())) errors.push(msg.text());
    });
    // Avoid overwriting the user's system clipboard during tests.
    await page.addInitScript(() => {
      Object.defineProperty(navigator,'clipboard',{value:{writeText:async text=>{ window.copied=text; }}});
      const send = window.fetch;
      window.fetch = async (url,options) => {
        if (url === '/v1/shares' && options?.body instanceof Blob) {
          window.cleanUpload = !(await options.body.text()).includes('local-only-metadata');
        }
        return send(url,options);
      };
    });
    return page;
  };
  const page=await open(), viewer=await open();
  await page.goto(origin+'/gallery');
  await page.getByRole('heading',{name:'Sign in to MangoSnip'}).waitFor();
  const icon = await page.locator('link[rel="icon"]').getAttribute('href');
  assert.equal(icon,'/assets/mangosnip.svg');
  const logo = await fetch(origin+icon);
  assert.equal(logo.status,200);
  assert.equal(logo.headers.get('content-type'),'image/svg+xml');
  assert.match(await logo.text(),/<svg\b/);
  await page.getByLabel('Username').fill(name);
  await page.getByLabel('Password',{exact:true}).fill(password);
  await snapshot(page,'login');
  await by(page,'Sign in').click();
  await page.getByText('Your gallery is empty').waitFor();
  assert.equal(await page.title(),'Screenshots · MangoSnip');
  await page.getByRole('link',{name:'MangoSnip gallery'}).waitFor();
  const urls = [];
  for (let i=0;i<3;i++) {
    const url = await share(page,i);
    urls.push(url);
    await by(page.locator('dialog'),'Copy link').click();
    assert.equal(await page.evaluate(()=>window.copied),url);
    const card = page.locator('article').filter({has:page.locator('a[href="'+new URL(url).pathname+'"]')});
    await by(card,'More actions').click();
    await by(page,'Edit caption').click();
    await page.getByLabel('Caption',{exact:true}).fill(['Project dashboard','Weekly review','Studio bookings'][i]);
    await by(page,'Save caption').click();
    await page.locator('dialog').waitFor({state:'hidden'});
  }
  await page.reload();
  await page.locator('article').nth(2).waitFor();
  await page.waitForFunction(()=>[...document.images].every(img=>img.naturalWidth===800));
  await snapshot(page,'gallery');
  await page.getByLabel('Sort screenshots').selectOption('caption');
  await page.locator('article').first().getByText('Project dashboard').waitFor();
  await page.locator('.thumb').first().click();
  await page.getByRole('heading',{name:'Project dashboard'}).waitFor();
  await page.keyboard.press('ArrowRight');
  await page.getByRole('heading',{name:'Studio bookings'}).waitFor();
  assert(await by(page,'Next screenshot').evaluate(e=>e === document.activeElement));
  await page.keyboard.press('Enter');
  await page.getByRole('heading',{name:'Weekly review'}).waitFor();
  assert(await by(page,'Previous screenshot').evaluate(e=>e === document.activeElement));
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+k');
  assert(await page.getByLabel('Search captions').evaluate(e=>e === document.activeElement));
  await by(page,'List view').click();
  await page.getByLabel('Search captions').fill('WEEK');
  await page.waitForFunction(()=>document.querySelectorAll('article').length===1);
  await page.getByRole('link',{name:'Weekly review',exact:true}).waitFor();
  await page.setViewportSize({width:375,height:720});
  await snapshot(page,'mobile');
  assert(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth));
  await by(page,'More actions').click();
  await by(page,'Edit caption').click();
  const literal='<probe> & "quotes"';
  await page.getByLabel('Caption',{exact:true}).fill(literal);
  await by(page,'Save caption').click();
  await page.getByText('No matches').waitFor();
  await by(page,'Clear search').click();
  await page.getByText(literal).waitFor();
  await viewer.goto(urls[1]);
  await viewer.getByText(literal).waitFor();
  assert.match(await viewer.locator('a[download]').getAttribute('download'),/^mangosnip-[a-f0-9]{32}\.png$/);
  assert.equal(await viewer.locator('probe').count(),0);
  await viewer.locator('.viewer img').click();
  await by(viewer,'Report').click();
  await viewer.getByLabel('Reason for reporting').fill('synthetic test');
  await by(viewer,'Send report').click();
  await viewer.getByText('Report sent to the server operator').waitFor();
  await by(page.locator('article').filter({hasText:literal}),'More actions').click();
  await by(page,'Delete').click();
  await by(page,'Delete').click();
  await page.getByText('Screenshot deleted and link revoked').waitFor();
  assert.equal((await viewer.reload()).status(),404);
  assert.equal((await fetch(urls[1].replace('/s/','/i/')+'.png')).status,404);
  assert.equal((await fetch(urls[1].replace('/s/','/t/')+'.png')).status,404);
  // Start a test desktop consent flow and intercept only its local callback.
  const challenge = createHash('sha256').update('v'.repeat(43)).digest('base64url');
  const redirect = 'http://127.0.0.1:32123/callback';
  const params = new URLSearchParams({response_type:'code',client_id:'mangosnip-desktop',
    redirect_uri:redirect,code_challenge:challenge,code_challenge_method:'S256',state:Buffer.alloc(32,97).toString('base64url')});
  await page.route(redirect+'?*',route=>route.fulfill({body:'Connected'}));
  await page.goto(origin+'/authorize?'+params);
  await by(page,'Connect desktop').click();
  await page.getByText('Connected').waitFor();
  assert.equal(new URL(page.url()).searchParams.get('state'),params.get('state'));
  await page.goto(origin+'/gallery');
  await by(page,'Account').click();
  await by(page,'Sign out').click();
  await page.getByLabel('Username').waitFor();
  await viewer.goto(origin);
  const guestUrl=await share(viewer,0,true);
  await by(viewer,'Copy link').click();
  await by(viewer,'Copied').waitFor();
  await by(viewer.locator('dialog'),'Delete').waitFor();
  await viewer.getByRole('link',{name:'View screenshot'}).click();
  await by(viewer,'Delete').waitFor();
  await page.goto(guestUrl);
  await page.locator('.viewer img').waitFor();
  assert.equal(await by(page,'Delete').count(),0);
  await by(viewer,'Delete').click();
  await by(viewer.locator('dialog'),'Delete').click();
  await viewer.getByLabel('Username').waitFor();
  assert.equal((await page.reload()).status(),404);
  assert.deepEqual(errors,[]);
}

(async () => {
  const port = net.createServer();
  port.listen(0,'127.0.0.1');
  await once(port,'listening');
  const bind='127.0.0.1:'+port.address().port;
  const origin='http://'+bind;
  port.close();
  await once(port,'close');
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'mangosnip-smoke-'));
  const env = Object.fromEntries(Object.entries(process.env).filter(([k])=>!/^(MANGOSNIP|LUMENSHOT)_/i.test(k)));
  Object.assign(env,{MANGOSNIP_DATA_DIR:dir,MANGOSNIP_BIND:bind});
  let child,browser;
  try {
    const user=spawnSync(executable,['create-user',name,'--password-stdin'],{windowsHide:true,env,input:password+'\n'});
    assert.equal(user.status,0,user.stderr?.toString() || user.error?.message);
    child=spawn(executable,[],{windowsHide:true,env,stdio:['ignore','ignore','inherit']});
    for(let i=0;i<60;i++){
      if ((await fetch(origin+'/healthz').catch(()=>null))?.ok) break;
      await delay(100);
    }
    browser=await chromium.launch({executablePath:process.env.CHROME_BIN,headless:true,
      args:['--disable-background-networking']});
    await smoke(origin,browser);
    console.log('Gallery, sign-in, two browser contexts, guest revocation and desktop consent passed.');
  }finally{
    if(browser) await browser.close();
    if(child && child.exitCode===null){
      const ended=once(child,'exit');
      child.kill();
      await ended;
    }
    fs.rmSync(dir,{recursive:true,force:true,maxRetries:3});
  }
})().catch(err=>{console.error(err,errors);process.exitCode=1;});
