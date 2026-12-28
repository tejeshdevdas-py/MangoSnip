'use strict';

const $ = id => document.getElementById(id);
const main = $('main'), modal = $('modal');
const authorization = location.pathname === '/authorize';
const linkId = location.pathname.match(/^\/s\/([a-f0-9]{32})$/)?.[1];
let account, policy, hideToast;

const paths = {
  plus:'M12 5v14M5 12h14',
  left:'M15 5l-7 7 7 7',
  right:'M9 5l7 7-7 7',
  down:'M6 9l6 6 6-6',
  sort:'M8 20V4m-4 4 4-4 4 4m4-4v16m-4-4 4 4 4-4',
  signout:'M11 4H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h6m-2-8h12m-5-5 5 5-5 5',
  check:'M5 12l5 5L20 6',
  lock:'M7 10V7a5 5 0 0 1 10 0v3M6 10h12a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2Z',
  external:'M14 4h6v6m0-6L10 14m9-1v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5',
  show:'M2 12S6 5 12 5s10 7 10 7-4 7-10 7S2 12 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  hide:'M3 3l18 18M6 6C3 8 2 12 2 12s4 7 10 7q3 0 5-1m4-3 1-3s-4-7-10-7l-2 .2M9 9a4 4 0 0 0 6 6',
  upload:'M4 15v4a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-4M7 9l5-5 5 5M12 4v11',
  link:'M9.5 14.5l5-5M8 9l-3.5 3.5a5 5 0 0 0 7 7L15 16M9 8l3.5-3.5a5 5 0 0 1 7 7L16 15',
  more:'M4.6 12a.75.75 0 1 0 1.5 0 .75.75 0 1 0-1.5 0M11.25 12a.75.75 0 1 0 1.5 0 .75.75 0 1 0-1.5 0M17.9 12a.75.75 0 1 0 1.5 0 .75.75 0 1 0-1.5 0',
  grid:'M5 3h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm11 0h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2h-3a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM5 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2Zm11 0h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2h-3a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2Z',
  list:'M4 5h1M9 5h11M4 12h1M9 12h11M4 19h1M9 19h11',
  search:'M18 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0M16 16l5 5',
  remove:'M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7',
  download:'M4 16v4h16v-4M7 10l5 5 5-5M12 3v12',
  close:'M6 6l12 12M6 18L18 6',
  edit:'M4 16l12-12 4 4-12 12-5 1zM14 6l4 4',
  photo:'M3 4h18v16H3zM3 17l5-5 4 4 3-3 6 6M16 9a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0',
  flag:'M5 21V4q4-3 8 0t7 0v10q-3 3-7 0t-8 0',
  monitor:'M3 4h18v13H3zM12 17v4M7 21h10'
};

function icon(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(ns, 'path');
  path.setAttribute('d', paths[name]);
  svg.append(path);
  return svg;
}

function el(tag, classes, ...children) {
  const node = document.createElement(tag);
  node.className = classes;
  node.append(...children);
  return node;
}
const row = (...nodes) => el('div', 'row', ...nodes);
const note = text => el('p', 'note', text);
const label = (name, field) => el('label', '', name, field);
const field = props => Object.assign(el('input', ''), props);
function button(text, action, classes = '', glyph = '') {
  const node = el('button', classes);
  node.type = 'button';
  if (glyph) node.append(icon(glyph));
  if (classes.includes('icon-button')) {
    node.title = text;
    node.setAttribute('aria-label', text);
  } else node.append(text);
  node.onclick = async () => {
    try { await action(); } catch (e) { showError(e); }
  };
  return node;
}
function anchor(title, href, classes = 'button', glyph = '') {
  const link = el('a', classes);
  link.href = href;
  if (glyph) link.append(icon(glyph));
  link.append(title);
  return link;
}

function toast(message) {
  clearTimeout(hideToast);
  const target = $('toast');
  target.textContent = message;
  target.hidden = false;
  hideToast = setTimeout(() => { target.hidden = true; }, 3200);
}
function showError(error) {
  const dest = modal.open ? modal : main;
  const message = dest.querySelector('.error') || el('p', 'error');
  message.setAttribute('role','alert');
  message.textContent = error.message;
  if (!message.parentNode) dest.append(message);
}
function dialog(title, ...children) {
  modal.className = '';
  modal.onkeydown = null;
  const heading = el('h2','', title);
  heading.id = 'modal-heading';
  modal.replaceChildren(el('div', 'modal-head', heading,
    button('Close', () => modal.close(), 'icon-button', 'close')), ...children);
  if (!modal.open) modal.showModal();
  else modal.querySelector('button').focus();
}
function form(submit, action, fields = [], style = 'primary', cancel = true) {
  const send = el('button', style, submit);
  send.type = 'submit';
  const error = el('p', 'error');
  error.setAttribute('role', 'alert');
  const dismiss = button('Cancel', () => modal.close());
  const controls = cancel ? el('div','row dialog-actions',dismiss,send) : send;
  const node = el('form', '', ...fields, error, controls);
  node.method = 'post';
  node.onsubmit = async event => {
    event.preventDefault();
    if (send.disabled) return;
    error.textContent = '';
    send.disabled = true;
    dismiss.disabled = true;
    send.textContent = 'Working…';
    const inModal = modal.contains(node);
    if (inModal) {
      modal.oncancel = e => e.preventDefault();
      modal.querySelector('.modal-head button').disabled = true;
    }
    try { await action(); }
    catch (e) { error.textContent = e.message; }
    finally {
      send.disabled = false;
      dismiss.disabled = false;
      send.textContent = submit;
      if (inModal) {
        modal.oncancel = null;
        modal.querySelector('.modal-head button').disabled = false;
      }
    }
  };
  return node;
}

async function api(path, method = 'GET', data, options = {}) {
  const headers = {};
  let body;
  if (method !== 'GET' && account && !options.guest) headers['X-CSRF-Token'] = account.csrf_token;
  if (options.guest) headers['X-Guest-Key'] = options.guest;
  if (options.key) headers['Idempotency-Key'] = options.key;
  if (data instanceof Blob) {
    headers['Content-Type'] = 'image/png';
    body = data;
  } else if (data !== undefined) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(data);
  }
  let response;
  try {
    response = await fetch('/v1/' + path, { method, headers, body,
      signal: AbortSignal.timeout(90000),
      credentials: options.guest || options.anonymous ? 'omit' : 'same-origin', redirect: 'error' });
  } catch {
    throw new Error(options.key ? 'No upload confirmation. Retry here to recover the same link.' :
      'No response. Check your connection and try again.');
  }
  if (response.status === 204) return;
  const value = await response.json().catch(() => null);
  if (!response.ok) {
    if (response.status === 401 && path === 'me') return null;
    throw new Error(value?.error || 'Request failed (' + response.status + '). Please try again.');
  }
  if (!value) throw new Error('Invalid response from server.');
  return value;
}

function updateHeader() {
  const header = $('account');
  header.replaceChildren();
  if (account) {
    const accountButton = button('Account', () => {
      dialog('Account',el('div','identity',
        el('span','avatar',account.username[0].toUpperCase()),
        el('div','info',el('strong','',account.username),note(location.host))),
        el('div','controls',anchor('My gallery','/gallery','button','photo'),
          button('Sign out', async () => {
            await api('logout','POST');
            if (authorization) location.reload();
            else location.replace('/login');
          },'danger','signout')));
    },'icon-button account-button');
    accountButton.append(el('span','avatar',account.username[0].toUpperCase()));
    accountButton.title = 'Signed in as ' + account.username;
    header.append(accountButton);
  } else if (linkId) header.append(anchor('Sign in', '/login'));
}

function login() {
  document.title = 'Sign in · LumenShot';
  document.body.className = 'welcome';
  main.classList.add('center');
  const username = field({required:true, name:'username', autocomplete:'username', maxLength:64});
  const password = field({required:true, type:'password', name:'password', autocomplete:'current-password'});
  const reveal = button('Show password',() => {
    const visible = password.type === 'password';
    password.type = visible ? 'text' : 'password';
    reveal.replaceChildren(icon(visible ? 'hide' : 'show'));
    reveal.title = visible ? 'Hide password' : 'Show password';
    reveal.setAttribute('aria-label', reveal.title);
    password.focus();
  }, 'icon-button','show');
  password.id='password';
  const passwordLabel = el('label','','Password');
  passwordLabel.htmlFor=password.id;
  const passwordField=el('div','password',passwordLabel,password,reveal);
  const signIn = form('Sign in', async () => {
    account = await api('login','POST',{username:username.value.trim(),password:password.value});
    password.value = '';
    updateHeader();
    if (authorization) return consent();
    location.replace('/gallery');
  }, [label('Username',username), passwordField], 'primary', false);
  const panel = el('section','panel',el('span','logo'),
    el('h1','',authorization?'Connect your desktop':'Sign in to LumenShot'),
    el('p','',authorization?'Use your gallery account to connect the desktop app.':
      'View your screenshots and manage shared links.'),signIn);
  if (!authorization && policy.allow_guests) {
    panel.append(el('hr',''),button('Share without an account', chooseFile, 'plain','upload'));
  }
  main.replaceChildren(panel);
}
function consent() {
  document.title = 'Connect desktop · LumenShot';
  document.body.className = 'welcome consent';
  main.classList.add('center');
  const request = Object.fromEntries(new URLSearchParams(location.search));
  const allow = form('Connect desktop', async () => {
    const { redirect_url } = await api('authorize', 'POST', request);
    const callback = new URL(redirect_url);
    if (callback.protocol !== 'http:' || callback.hostname !== '127.0.0.1' ||
        !callback.port || callback.pathname !== '/callback' ||
        callback.origin + callback.pathname !== request.redirect_uri ||
        callback.searchParams.get('state') !== request.state) {
      throw new Error('Invalid desktop callback. Start sign-in again.');
    }
    location.replace(callback.href);
  }, [], 'primary', false);
  main.replaceChildren(el('section','panel',
    el('span','emblem',icon('monitor')),el('h1','','Connect LumenShot desktop?'),
    el('p','details','The desktop app can share screenshots, view your gallery, edit captions and delete links as ' + account.username + '.'),
    el('p','alert','Continue only if you started sign-in on this computer.'),
    allow, anchor('Cancel','/gallery')));
}

const raw = shot => '/i/' + shot.id + '.png';
const view = shot => '/s/' + shot.id;
const title = shot => shot.caption || 'Screenshot ' + shot.id.slice(0,6);
function download(shot) {
  const link = anchor('Download',raw(shot),'button','download');
  link.download = 'lumenshot-' + shot.id + '.png';
  return link;
}
function meta(shot) {
  const date = new Date(shot.created_at * 1000);
  const text = date.toLocaleDateString(undefined,{month:'short',day:'numeric',year:'numeric'});
  const node = el('div','meta',el('span','',text),el('span','sep','·'),
    el('span','',shot.width+' × '+shot.height+' px'));
  node.title = date.toLocaleString();
  return node;
}
async function copy(shot) {
  try {
    await navigator.clipboard.writeText(shot.url);
    modal.close();
    toast('Link copied');
  } catch {
    const text = field({value:shot.url,readOnly:true});
    dialog('Copy link', label('Select and copy this link',text));
    text.select();
  }
}
function edit(shot) {
  const text = field({value:shot.caption,maxLength:500,placeholder:'Describe this screenshot'});
  dialog('Edit caption',form('Save caption', async () => {
    await api('shares/'+shot.id,'PATCH',{caption:text.value});
    modal.close();
    await loadPage();
    toast('Caption saved');
  }, [label('Caption',text), note('Anyone with the link can read this caption.')]));
  text.focus();
}
function remove(shot, guest) {
  dialog('Delete screenshot?', form('Delete',async () => {
    await api('shares/'+shot.id,'DELETE',undefined,{guest});
    modal.close();
    if (guest) {
      sessionStorage.removeItem('remove-'+shot.id);
      location.replace('/gallery');
    } else {
      await loadPage();
      toast('Screenshot deleted and link revoked');
    }
  },[note('This removes the screenshot and disables its link. Copies already downloaded will remain with their recipients.')],'danger solid'));
}
function report(shot) {
  const reason = field({required:true,maxLength:500});
  dialog('Report screenshot',form('Send report',async () => {
    await api('reports','POST',{id:shot.id,reason:reason.value},{anonymous:true});
    modal.close();
    toast('Report sent to the server operator');
  },[label('Reason for reporting',reason), note('The operator will receive this link and your description.')]));
}

function chooseFile() {
  const input = field({type:'file',accept:'image/png'});
  input.onchange = () => {
    if (input.files.length) preview(input.files[0]).catch(showError);
  };
  input.click();
}
async function preview(file) {
  if (file.type !== 'image/png' || file.size > policy.max_bytes) {
    throw new Error('Choose a PNG up to ' + Math.floor(policy.max_bytes / 1024) + ' KB.');
  }
  const header = new DataView(await file.slice(0,24).arrayBuffer());
  if (header.byteLength < 24 || header.getUint32(0) !== 0x89504e47 ||
      header.getUint32(4) !== 0x0d0a1a0a ||
      header.getUint32(16) * header.getUint32(20) > policy.max_pixels) {
    throw new Error('Choose a valid PNG of at most ' + policy.max_pixels.toLocaleString() + ' pixels.');
  }
  // Keep the original file and metadata on this device. Publish only the preview pixels.
  const img = el('canvas','preview');
  img.setAttribute('aria-label','Screenshot preview');
  const source = await createImageBitmap(file);
  try {
    img.width = source.width;
    img.height = source.height;
    const ctx = img.getContext('2d',{alpha:false});
    if (!ctx) throw new Error('Try a smaller image.');
    ctx.fillStyle = '#000';
    ctx.fillRect(0,0,img.width,img.height);
    ctx.drawImage(source,0,0);
  } finally { source.close(); }
  const png = await new Promise(resolve => img.toBlob(resolve,'image/png'));
  if (!png || png.size > policy.max_bytes) throw new Error('The rendered image is too large. Try a smaller PNG.');

  // Bind both keys to this preview so that retrying after a lost response returns the same link.
  const key = crypto.randomUUID();
  let guest;
  if (!account) {
    guest = Array.from(crypto.getRandomValues(new Uint8Array(32)),
      n => n.toString(16).padStart(2,'0')).join('');
    try {
      sessionStorage.setItem('test-key','1');
      sessionStorage.removeItem('test-key');
    } catch { throw new Error('Enable tab storage to keep the guest deletion key.'); }
  }
  const notice = policy.retention_secs ? ' Links expire after ' +
    (policy.retention_secs / 3600).toLocaleString(undefined,{maximumSignificantDigits:3}) + ' hours.' : '';
  const review = [img, el('p','file-name',file.name + ' · ' + img.width + ' × ' + img.height+' px'),
    el('p','alert',icon('link'),el('span','','Anyone with the link can view and download this image.' + notice,
      el('span','destination','Server · ' + location.host)))];
  if (location.protocol === 'http:') review.push(note('Local server. The link works only on this computer.'));
  if (guest) review.push(note('Guest uploads stay out of galleries. You can delete this screenshot only from this tab until it closes.'));
  dialog('Share screenshot',form('Create link', async () => {
    const shot = await api('shares','POST',png,{key,guest});
    if (guest) sessionStorage.setItem('remove-'+shot.id,guest);
    const text = field({value:shot.url,readOnly:true});
    text.onfocus = () => text.select();
    const copyLink = button('Copy link', async () => {
      if (!guest) return copy(shot);
      try {
        await navigator.clipboard.writeText(shot.url);
        copyLink.textContent = 'Copied';
      } catch {
        text.focus();
        text.select();
        copyLink.textContent = 'Copy manually';
      }
    },'primary','link');
    const actions = row(copyLink,anchor('View screenshot',view(shot)));
    const parts = [label('Anyone with this link can view',text), actions];
    if (guest) {
      parts.push(note('To revoke the link, open it in this tab and choose Delete before closing the tab.'),
        button('Delete',() => remove(shot,guest),'danger','remove'));
    }
    dialog('Link ready',el('div','success',icon('check')),...parts);
    if (account) {
      search.value = '';
      sort.value = 'newest';
      offset = 0;
      loadPage().catch(showError);
    }
  },review));
}

function actions(shots, index) {
  const shot = shots[index];
  const image = Object.assign(el('img','miniature'),{src:'/t/'+shot.id+'.png',alt:''});
  dialog('Screenshot actions',
    el('div','identity',image,el('div','info',el('strong','',title(shot)),meta(shot))),
    el('div','controls',
    button('Quick Look', () => quickLook(shots,index),'','show'),
    anchor('View screenshot',view(shot),'button','external'),
    button('Copy link', () => copy(shot),'','link'),
    button('Edit caption', () => edit(shot),'','edit'),
    download(shot),el('hr',''),
    button('Delete', () => remove(shot),'danger','remove')));
}
// Keep the full image out of the grid. Fetch it only when the owner opens a preview.
function quickLook(shots, index, direction = 0) {
  const shot = shots[index];
  const image = Object.assign(el('img',''),{src:raw(shot),alt:title(shot)});
  const stage = el('figure','look-stage',image);
  image.onerror = () => stage.replaceChildren(note('This screenshot is unavailable.'));
  const step = delta => {
    if (shots[index+delta]) quickLook(shots,index+delta,delta);
  };
  const previous = button('Previous screenshot',()=>step(-1),'icon-button','left');
  const next = button('Next screenshot',()=>step(1),'icon-button','right');
  previous.disabled = index === 0;
  next.disabled = index === shots.length-1;
  const nav = el('div','look-nav',previous,el('span','',String(index+1)+' / '+shots.length),next);
  const controls = row(download(shot),button('Copy link',()=>copy(shot),'primary','link'),
    button('More actions',()=>actions(shots,index),'icon-button','more'));
  dialog(title(shot),stage,el('div','toolbar look-controls',nav,controls));
  modal.className = 'look';
  if (direction) {
    const target = direction > 0 ? next : previous;
    (target.disabled ? nav.querySelector('button:enabled') : target).focus();
  }
  modal.onkeydown = event => {
    if (event.key === 'ArrowLeft') step(-1);
    if (event.key === 'ArrowRight') step(1);
  };
}

// Keep navigation tied to this page even if a pending search refreshes the grid.
function card(shot, index, shots) {
  const thumb = el('img','');
  thumb.alt = title(shot);
  thumb.loading = 'lazy';
  thumb.src = '/t/' + shot.id + '.png';
  const name = anchor(title(shot),view(shot),'card-title');
  name.title = title(shot);
  const preview = anchor(thumb,view(shot),'thumb');
  preview.setAttribute('aria-label','Preview '+title(shot));
  preview.title = 'Quick Look';
  preview.onclick = event => {
    if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    quickLook(shots,index);
  };
  preview.onkeydown = event => {
    if (event.key === ' ') { event.preventDefault(); quickLook(shots,index); }
  };
  return el('article','card',preview,
    el('div','card-footer',el('div','info',name,meta(shot)),
      el('div','actions',
        button('Copy link', () => copy(shot),'icon-button','link'),
        button('More actions', () => actions(shots,index),'icon-button','more'))));
}

const search = field({type:'search',placeholder:'Search captions',maxLength:500});
search.setAttribute('aria-label','Search captions');
const contents = el('section','grid');
const count = el('span','count');
count.setAttribute('aria-live','polite');
const sort = el('select','');
sort.setAttribute('aria-label','Sort screenshots');
for (const [value,name] of [['newest','Newest first'],['oldest','Oldest first'],['caption','Caption'],['largest','Largest first']]) {
  sort.append(new Option(name,value));
}
const paging = el('nav','page-nav');
const pageSize = 24;
let offset = 0, sequence = 0;

async function loadPage() {
  const request = ++sequence;
  const query = search.value.trim();
  const params = new URLSearchParams({limit:pageSize,offset,q:query,order:sort.value});
  const result = await api('me/shares?'+params);
  if (request !== sequence) return;
  if (offset > 0 && result.total <= offset) {
    offset = Math.max(0, Math.ceil(result.total/pageSize)-1) * pageSize;
    return loadPage();
  }
  count.textContent = result.total.toLocaleString();
  main.querySelector(':scope > .error')?.remove();
  paging.replaceChildren();
  contents.replaceChildren(...result.items.map(card));
  if (!result.items.length) {
    const empty = el('div','empty',el('span','emblem',icon(query?'search':'photo')),
      el('h3','',query?'No matches':'Your gallery is empty'),
      el('p','',query?'Try a different caption or clear your search.':
        'Share a PNG here or sign in from the desktop app to add your first screenshot.'));
    if (query) empty.append(button('Clear search', () => { search.value = ''; return loadPage(); }));
    else empty.append(button('Share PNG',chooseFile,'primary','plus'));
    contents.append(empty);
  }
  if (result.total > pageSize) {
    const change = async direction => {
      offset += pageSize * direction;
      await loadPage();
      window.scrollTo(0,0);
    };
    const prev = button('Previous',() => change(-1));
    const next = button('Next',() => change(1));
    prev.disabled = offset === 0;
    next.disabled = offset + pageSize >= result.total;
    paging.append(prev, el('span','hint', (1+offset/pageSize)+' of '+Math.ceil(result.total/pageSize)),next);
  }
}

async function gallery() {
  document.title = 'Screenshots · LumenShot';
  document.body.className = 'library';
  const display = el('div','segments');
  function layout(name) {
    contents.className = name;
    for (const option of display.children) {
      option.setAttribute('aria-pressed',String(name === option.value));
    }
  }
  for (const name of ['grid','list']) {
    const option = button(name === 'grid' ? 'Grid view' : 'List view',() => layout(name),'icon-button',name);
    option.value = name;
    display.append(option);
  }
  layout('grid');
  sort.onchange = () => { offset=0; loadPage().catch(showError); };
  let delay;
  search.oninput = () => {
    clearTimeout(delay);
    delay = setTimeout(() => { offset = 0; loadPage().catch(showError); }, 180);
  };
  const shortcut = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘ K' : 'Ctrl K';
  const find = el('label','search',icon('search'),search,el('kbd','',shortcut));
  window.addEventListener('keydown',event => {
    if (!modal.open && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      search.focus();
      search.select();
    }
  });
  const share = button('Share PNG',chooseFile,'primary share','plus');
  $('header-tools').replaceChildren(find,share);
  const order = el('label','order',icon('sort'),sort,icon('down'));
  const filters = el('div','filters',order,display);
  const heading = el('div','title-row',el('h1','','Screenshots'),count);
  const top = el('div','toolbar gallery-title',heading,filters);
  main.replaceChildren(top,contents,paging);
  await loadPage();
}

async function publicView() {
  document.body.className = 'public';
  const shot = await api('shares/'+linkId);
  document.title = title(shot)+' · LumenShot';
  const img = el('img','');
  img.alt = title(shot);
  img.src = raw(shot);
  img.onerror = () => { viewer.replaceChildren(note('This screenshot is unavailable.')); };
  const viewer = el('figure','viewer',img);
  img.onclick = () => viewer.classList.toggle('full');
  img.tabIndex = 0;
  img.setAttribute('role','button');
  img.title = 'Toggle actual size';
  img.onkeydown = e => {
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); img.click(); }
  };
  const tools = row(download(shot),button('Copy link',() => copy(shot),'primary','link'));
  const footer = el('div','toolbar public-foot',el('p','note',icon('link'),'Anyone with this link can view the screenshot.'),
    button('Report',() => report(shot),'plain','flag'));
  let guest;
  try { guest = sessionStorage.getItem('remove-'+shot.id); } catch { /* Read-only browsing. */ }
  if (guest) tools.append(button('Delete',() => remove(shot,guest),'danger','remove'));
  main.replaceChildren(el('div','toolbar public-title',el('div','detail-title',
    el('h1','',title(shot)),meta(shot)),tools),viewer,footer);
}

async function start() {
  [policy,account] = await Promise.all([api('info'),api('me')]);
  updateHeader();
  if (linkId) return publicView();
  if (!account) return login();
  if (authorization) return consent();
  return gallery();
}
window.addEventListener('pageshow', event => { if (event.persisted) location.reload(); });
start().catch(e => {
  main.replaceChildren(el('h1','','Unable to open LumenShot'),note(e.message),
    anchor('Return to gallery','/gallery'));
});
