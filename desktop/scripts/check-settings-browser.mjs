// Exercise the real App/Help components in Chromium, with synthetic IPC only.
import { build } from 'vite';
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const root = fileURLToPath(new URL('..', import.meta.url));
const browser =
  process.env.DJHX_TEST_BROWSER || 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
async function cleanupProfile(directory) {
  const local = path.resolve(root, '../.local');
  if (
    path.dirname(directory) !== local ||
    !path.basename(directory).startsWith('settings-browser-')
  ) {
    throw new Error('unsafe profile cleanup');
  }
  await rm(directory, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
const probe = `
import {mockIPC} from '@tauri-apps/api/mocks';
import {emit} from '@tauri-apps/api/event';
import {mount,tick} from 'svelte';
import App from '/src/App.svelte';
import '/src/style.css';
const profile={id:'fixture',kind:'account',label:'Synthetic account',server_url:'https://example.invalid',username:'fixture',device_id:'device',read_only:false};
const devices=Array.from({length:18},(_,i)=>({id:String(i),name:'Synthetic device '+i,created_at:'2026-11-24T00:00:00Z',last_seen_at:null,expires_at:'2027-01-01T00:00:00Z',revoked_at:null,current:i===0}));
let deviceReads=0,shareReads=0,installRequests=0,starts=0,importRequests=0,returnReads=0,noteReads=0,installerCalls=0,released=0,lifecycleRejected=false;
const memo={id:'test-note',title:'Synthetic update return',content:'Synthetic update return',created_at:'2026-11-24T00:00:00Z',updated_at:'2026-11-24T00:00:00Z',save_state:'saved',generation:'1',sync_state:'synced',deleted:innerWidth===829,conflict:null};
Object.assign(devices.at(-1),{revoked_at:'2026-11-25T00:00:00Z',can_remove:true});
const jobs=[{task_id:'one',dataset_id:'a',target:{kind:'native',path:'/tmp/backups'},enabled:true}];
let finishConfirmation,confirmations=0,forgotten=0,removed=0;
window.confirm=()=>{throw new Error('must await host confirmation');};
let finishInstall;
let pendingExport,exportedPage,revealedPage,rechecks=0,failReveal=false;
const releasedPages=[];
let finishBackup;
let verifications=0,failBackup=false;
let status={service_id:'service',revision:1,network:'metered',phase:'idle',target:'linux-x86_64-deb',current_version:'1.0.0',auto_check:true,download_policy:'unmetered',download_source:'memo',install_method:'system',install_block_reason:null,manual_download_supported:true};
let presentation={theme:'system',language:'en',time_zone:'Asia/Shanghai',markdown_lint_enabled:true,split_scroll_sync:true,editor_mode:'source',outline_visible:false,note_list_visible:true};
let writeFailure=false;
mockIPC((cmd,args)=>{
 if(cmd==='read_presentation')return presentation;
 if(cmd==='take_update_return'){
    returnReads++;
    if(innerWidth===830)window.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight'}));
    return {note_id:memo.id,profile_id:innerWidth===800?'unrelated':profile.id};
 }
 if(cmd==='finish_lifecycle'){lifecycleRejected=!args.saved;return;}
 if(cmd==='install_update'){
   installerCalls++;
   if(args.attemptId!=='attempt'||args.version!=='1.1.0'||args.noteId!==(innerWidth===1220?memo.id:null))throw 'invalid intent';
   return new Promise((_,reject)=>{finishInstall=()=>reject('UPDATE_LINUX_AUTH');});
 }
 if(cmd==='abandon_update_install'){if(args.attemptId==='attempt')released++;return;}
 if(cmd==='write_presentation'){if(writeFailure)throw 'PREFERENCES_STORAGE';presentation=args.display;return;}
 if(cmd==='storage_overview')return {registered:true,locations_revision:'1',categories:[{category:'config',path:'/tmp/'+('long-path-'.repeat(80)),source:'saved',readable:true,writable:true,bytes:17,backup_scope:'excluded'}]};
 if(cmd==='backup_schedule_status')return JSON.stringify({dataset_id:'a',jobs});
 if(cmd==='confirm_settings_removal'){
  confirmations++;
  return new Promise((resolve,reject)=>{finishConfirmation={action:args.action,resolve,reject};});
 }
 if(cmd==='delete_backup_schedule'){removed++;if(args.taskId==='one')jobs.pop();return;}
 if(cmd==='write_dataset_backup'){
  if(failBackup)throw 'STORAGE_FORMAT_INVALID';
  starts++;return new Promise(resolve=>{finishBackup=resolve;});
 }
 if(cmd==='check_dataset_backup'){
  verifications++;
  if(verifications===3)return JSON.stringify({completeness:'complete',missing_count:'0',
   profiles:[{profile_id:'only',kind:'local',schema_version:3}],missing_attachments:[],truncated:false});
  if(verifications===4)throw 'STORAGE_FORMAT_INVALID';
  if(verifications===5)throw 'STORAGE_CORRUPT_ARCHIVE';
  const single=verifications===1;
  return JSON.stringify({completeness:single?'incomplete':'complete',missing_count:single?'1':'0',
   profiles:Array.from({length:single?1:2},(_,i)=>({profile_id:'space-'+i,kind:'local',schema_version:3})),
   missing_attachments:single?[{profile_id:'space-0',digest:'fixture',reason:'missing'}]:[],truncated:false});
 }
 if(cmd==='import_preferences')importRequests++;
 if(cmd==='begin_update_install'){installRequests++;return 'attempt';}
 if(cmd==='runtime_info')return {version:'1.0.0',linux:true,tray_available:true,debug_http:false};
 if(cmd==='system_appearance')return false;
 if(cmd==='core_invoke'){
  const r=JSON.parse(args.requestJson);if(r.action==='devices')deviceReads++;if(r.action.includes('share'))shareReads++;
  if(r.action==='get')noteReads++;
  if(r.action==='forget_device'){forgotten++;if(r.profile_id===profile.id&&r.id==='17')devices.pop();}
  const data=r.action==='get'?memo:r.action==='state'?{profile,profiles:[profile],share_session:profile.kind==='account'?'fixture-session':null,sync:{state:'synced',pending:0,error:null,last_success:'2026-11-24T00:00:00Z'},event_seq:'0',credential_persistent:true,local_import_count:0}:r.action==='devices'?devices:r.action==='list'?[]:r.action==='local_image_usage'?{local_bytes:0}:null;
  return JSON.stringify({ok:true,data});
 }
 if(cmd==='export_verified_update')return new Promise(resolve=>{pendingExport={pageId:args.pageId,resolve};});
 if(cmd==='update_invoke'){
  if(args.action==='recheck_install')rechecks++;
  if(args.action==='release_export'){
   releasedPages.push(args.pageId);
   if(exportedPage===args.pageId){exportedPage=undefined;status={...status,revision:status.revision+1,can_reveal_export:false};}
  }
  if(args.action==='reveal_export'){
   if(failReveal){status={...status,revision:status.revision+1,can_reveal_export:false};throw 'UPDATE_CHANGED';}
   revealedPage=args.pageId;
  }
  if(args.action==='preferences'){status={...status,revision:status.revision+1,auto_check:args.autoCheck,download_policy:args.downloadPolicy};}
  return JSON.stringify(status);
 }
 return null;
},{shouldMockEvents:true});
const errors=[];window.addEventListener('error',e=>errors.push(e.message));window.addEventListener('unhandledrejection',e=>errors.push('unhandled rejection '+(e.reason?.message??e.reason)));
mount(App,{target:document.getElementById('app')});
const settle=async()=>{await tick();await new Promise(r=>setTimeout(r,40));};
const assert=(v,m)=>{if(!v)throw new Error(m);};
try{
 await settle();await settle();
 assert(returnReads===1,'did not consume return exactly once');
 assert(noteReads===([800,830].includes(innerWidth)?0:1),'unexpected note lookup '+noteReads+' at '+innerWidth);
 assert(!!document.querySelector('.document-title')===(innerWidth===1220),'incorrect startup navigation at '+innerWidth);
 const settings=document.querySelector('.rail-bottom .rail-button');
 assert(settings,'settings entry');settings.focus();settings.click();await settle();
 const dialog=document.querySelector('.settings-dialog');assert(dialog,'dialog');
 const body=dialog.querySelector('.dialog-content');const heights=[];
 assert(window.parent.location.pathname.endsWith(innerWidth+','+innerHeight),'frame viewport mismatch '+innerWidth+','+innerHeight);
 const key=(el,key,extra={})=>el.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true,cancelable:true,...extra}));
 const filter=dialog.querySelector('[role=combobox]');
 const select=dialog.querySelector('.compact-settings');
 const compact=dialog.clientWidth<780;
 assert(!!select.getClientRects().length===compact,'wrong responsive mode');
 const go=async(id)=>{
  const btn=dialog.querySelector('[data-category="'+id+'"]');
  assert(btn&&btn.textContent.trim()&&btn.hasAttribute('aria-current')===(body.dataset.page===id),'missing navigation '+id);
  if(compact){select.value=id;select.dispatchEvent(new Event('change',{bubbles:true}));}else{btn.click();}
  await settle();
  assert(body.dataset.page===id,'wrong page '+id);
  assert(body.scrollWidth <= body.clientWidth+1,'horizontal scroll '+id);
 };
 const search=async(term)=>{
  key(document.activeElement,'k',{ctrlKey:true});await settle();
  assert(document.activeElement===filter,'search shortcut');
  filter.value=term;filter.dispatchEvent(new Event('input',{bubbles:true}));await settle();
 };
 await search('设备');key(filter,'Enter',{isComposing:true});await settle();
 assert(body.dataset.page==='appearance','IME Enter intercepted');
 await search('Signed-in devices');key(filter,'Enter');await settle();
 assert(body.dataset.page==='accounts'&&deviceReads===0,'search made a device request');
 await search('Move preferences');key(filter,'Enter');await settle();
 assert(document.activeElement.dataset.option==='move_config','did not focus advanced move control');
 await search('分享管理');key(filter,'Enter');await settle();
 assert(body.dataset.page==='sync'&&deviceReads===0&&shareReads===0,'search loaded shares');
 await search('invalid_search');assert(!dialog.querySelector('[role=option]'),'unexpected search result');
 key(filter,'Escape');await settle();assert(!filter.value&&document.querySelector('.settings-dialog'),'search Escape closed dialog');
 const beforeSearch=rechecks;
 await search('热点');key(filter,'Enter');await settle();
 assert(document.activeElement.closest('[data-option="metered"]'),'hotspot search target');
 assert(rechecks===beforeSearch,'search started an installation probe');
 await search(' zIp ');key(filter,'Enter');await settle();assert(document.activeElement.closest('[data-option="zip"]'),'ZIP search target');
 for(const id of ['appearance','accounts','sync','preferences','storage','backup','updates','accounts','appearance']){
  await go(id);
  heights.push(dialog.getBoundingClientRect().height);
  assert(body.scrollTop===0,'tab scroll reset');
  if(id==='accounts'){assert(body.scrollHeight>body.clientHeight,'long devices scroll internally');body.scrollTop=150;}
 }
 assert(deviceReads===1,'device list refetched on navigation');
 assert(importRequests===0,'unexpected preferences import');
 const exerciseRemoval=async(page,label,action,count)=>{
  await go(page);
  const findRemoval=()=>[...body.querySelectorAll('button')].find(b=>b.textContent.trim()===label);
  for(const result of ['cancel','failure','unexpected','navigate','accept']){
   const button=findRemoval(),before=confirmations;
   assert(button&&!button.disabled,'cannot retry '+label+' '+result);
   button.click();button.click();await settle();
   assert(button.disabled&&confirmations===before+1&&finishConfirmation.action===action&&count()===0,'early or duplicate '+action);
   if(result==='navigate')await go('appearance');
   if(result==='failure')finishConfirmation.reject('DIALOG_FAILED');
   else finishConfirmation.resolve(result==='unexpected'?'true':result!=='cancel');
   await settle();
   if(result==='navigate')await go(page);
   assert(count()===(result==='accept'?1:0),'unexpected '+action+' after '+result);
  }
  assert(!findRemoval(),'wrong target '+action);
 };
 await exerciseRemoval('accounts','Remove record','revoked_device',()=>forgotten);
 await exerciseRemoval('backup','Remove schedule','backup_schedule',()=>removed);
 await go('backup');
 const archive=dialog.querySelector('[data-option=archive]');
 const verify=[...archive.querySelectorAll('button')].find(button=>button.textContent.trim()==='Verify backup…');
 const receipt=()=>archive.querySelector('[role=status]')?.textContent.replace(/\\s+/g,' ').trim();
 verify.click();await settle();
 assert(receipt()==='Archive incomplete · 1 space · 1 missing or corrupt attachment','single backup counts: '+receipt());
 verify.click();await settle();
 assert(receipt()==='Archive complete · 2 spaces · 0 missing or corrupt attachments','plural backup counts: '+receipt());
 verify.click();await settle();
 assert(receipt()==='Archive complete · 1 space · 0 missing or corrupt attachments','independent counts: '+receipt());
 verify.click();await settle();
 const alertText=archive.querySelector('[role=alert]')?.textContent;
 assert(!receipt()&&alertText?.includes('file format')&&alertText.includes('STORAGE_FORMAT_INVALID'),'invalid backup replaced prior report');
 verify.click();await settle();
 assert(archive.querySelector('[role=alert]')?.textContent.includes('file format'),'corrupt archive has no guidance');
 failBackup=true;
 archive.querySelector('button').click();await settle();
 const createError=archive.querySelector('[role=alert]')?.textContent;
 assert(createError?.includes('STORAGE_FORMAT_INVALID')&&!createError.includes('file format'),'creation reported unreadable archive');
 failBackup=false;
 await go('appearance');
 const themes=dialog.querySelectorAll('[name=theme]');
 themes[2].click();await settle();assert(document.documentElement.dataset.theme==='dark'&&themes[2].checked,'dark preference not applied');
 writeFailure=true; themes[1].click();await settle();
 assert(document.documentElement.dataset.theme==='dark'&&themes[2].checked&&dialog.querySelector('[role=alert]'),'failed theme persisted');
 writeFailure=false;dialog.querySelector('[role=alert] button').click();await settle();
 assert(document.documentElement.dataset.theme==='light'&&themes[1].checked,'theme retry failed');
 const lang=dialog.querySelector('[data-option=language]');
 lang.value='zh-CN';lang.dispatchEvent(new Event('change',{bubbles:true}));await settle();
 assert(document.documentElement.lang==='zh-CN','language did not change');
 for(const id of ['accounts','sync','preferences','storage','backup','updates','appearance'])await go(id);
 assert(Math.max(...heights)-Math.min(...heights)<2,'dialog height varies: '+heights);
 const checkbox=dialog.querySelector('[aria-labelledby="lint-help-label"]');const checked=checkbox.checked;
 const help=dialog.querySelector('[data-help]');const trigger=help.querySelector('.help-trigger');
 assert(!trigger.closest('label,h3'),'trigger nested in label/h3');
 assert(!trigger.hasAttribute('aria-describedby'),'describedby on trigger');
 const heading=help.querySelector('.help-heading');
 // Heading is plain, selectable text and does not toggle the disclosure.
 const headingRange=document.createRange();headingRange.selectNodeContents(heading);
 const selection=window.getSelection();selection.removeAllRanges();selection.addRange(headingRange);
 assert(selection.toString()===heading.textContent,'heading cannot be selected');
 selection.removeAllRanges();
 heading.dispatchEvent(new MouseEvent('click',{bubbles:true}));await settle();
 assert(!help.classList.contains('open'),'heading click toggled help');
 const trigRect=trigger.getBoundingClientRect();assert(trigRect.width>=36&&trigRect.height>=36,'small target');
 trigger.click();await settle();
 assert(help.classList.contains('open'),'trigger did not open help');
 assert(trigger.getAttribute('aria-expanded')==='true','expanded state');
 assert(checkbox.checked===checked,'help changed preference');
 assert(document.getElementById(checkbox.getAttribute('aria-describedby')),'missing description');
 const prose=help.querySelector('.help-body');prose.focus();await settle();
 assert(help.classList.contains('open'),'focusing description closed it');
 const range=document.createRange();range.selectNodeContents(prose);selection.removeAllRanges();selection.addRange(range);
 assert(selection.toString()===prose.textContent,'description cannot be selected');
 assert(getComputedStyle(prose).userSelect==='text','description selection disabled');
 document.body.dispatchEvent(new FocusEvent('focusin',{bubbles:true}));await settle();assert(help.classList.contains('open'),'body focus collapsed selected prose');
 selection.removeAllRanges();
 trigger.click();await settle();
 const beforeHelpHeight=dialog.getBoundingClientRect().height;
 for(let i=0;i<20;i++){trigger.click();await settle();assert(help.classList.contains('open'),'help opens');assert(Math.abs(dialog.getBoundingClientRect().height-beforeHelpHeight)<2,'help grew dialog');assert(trigger.getAttribute('aria-expanded')==='true','expanded state');trigger.focus();trigger.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));await settle();assert(!help.classList.contains('open'),'Escape closes help');assert(document.querySelector('.settings-dialog'),'Escape closed dialog');assert(document.activeElement===trigger,'focus returns');}
 trigger.click();await settle();
 body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await settle();
 assert(help.classList.contains('open'),'pointerdown outside closed help');
 prose.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await settle();
 body.dispatchEvent(new MouseEvent('click',{bubbles:true}));await settle();
 assert(help.classList.contains('open'),'drag-select overshoot collapsed prose');
 prose.focus();await settle();
 prose.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}));await settle();
 assert(!help.classList.contains('open'),'Esc from body did not close help');
 assert(document.activeElement===trigger,'Esc from body did not return focus');
 assert(document.querySelector('.settings-dialog'),'Esc closed dialog');
 trigger.click();await settle();
 body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await settle();
 body.dispatchEvent(new MouseEvent('click',{bubbles:true}));await settle();
 assert(!help.classList.contains('open'),'outside click closes help');
 // Dual help on the data tab: activating one must neither close the other nor be swallowed by a pointerdown-time layout shift.
 await go('backup');
 const helps=[...dialog.querySelectorAll('[data-help]')];
 assert(helps.length>=2,'expected two helps on data tab');
 const [topHelp,bottomHelp]=helps;
 const pointerClick=async(el)=>{el.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));el.dispatchEvent(new PointerEvent('pointerup',{bubbles:true}));el.dispatchEvent(new MouseEvent('click',{bubbles:true}));await settle();};
 topHelp.querySelector('.help-trigger').click();await settle();
 const bottomRect=bottomHelp.querySelector('.help-trigger').getBoundingClientRect();
 bottomHelp.querySelector('.help-trigger').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await settle();
 assert(Math.abs(bottomHelp.querySelector('.help-trigger').getBoundingClientRect().top-bottomRect.top)<1,'layout shifted under pointer before click');
 await pointerClick(bottomHelp.querySelector('.help-trigger'));
 assert(topHelp.classList.contains('open'),'top help closed by bottom activation');
 assert(bottomHelp.classList.contains('open'),'bottom help did not open (click swallowed)');
 body.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}));await settle();
 body.dispatchEvent(new MouseEvent('click',{bubbles:true}));await settle();
 assert(!topHelp.classList.contains('open')&&!bottomHelp.classList.contains('open'),'outside click did not close both');
 bottomHelp.querySelector('.help-trigger').click();await settle();
 await pointerClick(topHelp.querySelector('.help-trigger'));
 assert(bottomHelp.classList.contains('open'),'bottom help closed by top activation');
 assert(topHelp.classList.contains('open'),'top help did not open');
 // Restore the same dataset operation through actual unmounts.
 dialog.querySelector('[data-option=archive] button').click();await settle();
 await go('preferences');await go('backup');
 assert(starts===1&&dialog.querySelector('[data-option=archive]').getAttribute('aria-busy')==='true','backup lost on remount');
 finishBackup('ok');await settle();
 assert(dialog.querySelector('[data-option=archive] [role=status]'),'backup receipt lost');
 profile.kind='local';await new Promise(r=>setTimeout(r,1200));await settle();await go('accounts');
 assert(!dialog.querySelector('.device-list'),'local profile fixture refreshed');
 const devicesTrigger=dialog.querySelector('[data-option=devices] .help-trigger');assert(devicesTrigger,'devices help trigger');
 devicesTrigger.focus();key(devicesTrigger,'Tab');await settle();
 assert(document.activeElement===filter,'help trigger did not wrap focus');
 key(filter,'Tab',{shiftKey:true});await settle();assert(document.activeElement===devicesTrigger,'reverse wrap');
 const zh=innerWidth===829||innerWidth===1220;
 if(!zh){
  await go('appearance');
  const language=dialog.querySelector('[data-option=language]');
  language.value='en';language.dispatchEvent(new Event('change',{bubbles:true}));await settle();
 }
 const hasText=(en,cn)=>body.textContent.includes(zh?cn:en);
 const savedPackage=()=>hasText('Package saved.','已另存安装包。');
 await go('updates');
 const policy=dialog.querySelector('[data-option=policy]');
 policy.value='notify';policy.dispatchEvent(new Event('change',{bubbles:true}));await settle();assert(status.download_policy==='notify','notify policy');
 policy.value='manual';policy.dispatchEvent(new Event('change',{bubbles:true}));await settle();assert(!status.auto_check&&status.download_policy==='notify','manual policy');
 policy.value='auto';policy.dispatchEvent(new Event('change',{bubbles:true}));await settle();assert(status.auto_check&&status.download_policy==='unmetered','auto policy');
 const snapshot=async(patch)=>{status={...status,...patch,revision:status.revision+1};await emit('memo-update',JSON.stringify(status));await settle();};
 const updateAction=name=>body.querySelector('[data-action="'+name+'"]');
 const view=()=>document.querySelector('[data-action=view-update]');
 const restart=()=>document.querySelector('[data-action=restart-update]');
 const candidate={version:'1.1.0',size:5000,notes:'Synthetic update',sha256:'a'.repeat(64)};
 await snapshot({target:'system-managed',install_method:undefined});
 assert(body.querySelector('[data-channel=system-managed]')&&!body.querySelector('select')&&!hasText('No DEB','此架构')&&!hasText('Download latest DEB','下载最新 DEB'),'managed build offered an updater or misreported architecture');
 await snapshot({manual_download_supported:false});
 assert(hasText('No DEB is available','此架构没有可用的 DEB')&&!body.querySelector('select'),'wrong architecture offered an updater');
 await snapshot({target:'linux-browser-deb',manual_download_supported:true,selected_package_url:'https://example.invalid/download'});
 assert(hasText('Download latest DEB','下载最新 DEB')&&!updateAction('check-update')&&!body.querySelector('select[data-option=policy]'),'browser-only build offered automation');
 await snapshot({target:'linux-x86_64-deb',phase:'available',catalog_verified:true,candidate,network:'unknown',wait_reason:'unknown',can_download:true,install_method:'manual',install_block_reason:'held'});
 assert(body.querySelector('select[data-option=policy]').value==='auto'&&hasText('Manual installation','手动安装')&&!hasText('Manual updates','手动更新')&&hasText('package is on hold','系统已锁定此软件包'),'install capability replaced download policy');
 assert(hasText('Automatic download paused','已暂停自动下载')&&hasText('Allow metered or unknown','允许计费或费用未知')&&updateAction('download-update'),'missing unknown-cost download control');
 await snapshot({deferred:candidate.version});
 assert(!hasText('Automatic download paused','已暂停自动下载'),'network hint overrode a deferred update');
 await snapshot({deferred:null,phase:'pending_verification',catalog_verified:false,cache_pending:true,can_download:false,wait_reason:null});
 assert(hasText('Check when online','请联网检查')&&updateAction('check-update')&&!updateAction('recheck-install')&&!updateAction('download-update'),'cache without current catalog offered a local recheck');
 await snapshot({catalog_verified:true,wait_reason:'package_identity'});
 assert(body.textContent.includes('dpkg-deb')&&!hasText('Check when online','请联网检查')&&!updateAction('install-update')&&!updateAction('export-update')&&!updateAction('download-update'),'pending package accepted or misdiagnosed');
 const beforeRecheck=rechecks;updateAction('recheck-install').click();await settle();
 assert(rechecks===beforeRecheck+1&&!installRequests,'recheck did not use the local command');
 await snapshot({phase:'ready',cache_pending:false,package_verified:true,can_export:true,can_install:false,wait_reason:null,install_method:'checking',install_block_reason:null});
 assert(updateAction('export-update')&&!updateAction('install-update')&&!restart()&&!view(),'capability probe blocked export or allowed installation');
 await snapshot({install_method:'blocked',install_block_reason:'transaction',can_export:false});
 assert(updateAction('recheck-install')&&!updateAction('export-update')&&!updateAction('check-update')&&!restart()&&!view(),'pending transaction allowed conflicting actions');
 await snapshot({install_method:'manual',install_block_reason:'tools',can_export:true});
 assert(view()&&!restart()&&!updateAction('install-update')&&updateAction('export-update')&&updateAction('recheck-install'),'missing manual-install actions');
 updateAction('export-update').click();await settle();
 const stale=pendingExport;
 await go('appearance');
 assert(stale.pageId&&releasedPages.includes(stale.pageId),'pending picker was not released on navigation');
 await go('updates');
 stale.resolve(true);await settle();
 assert(!savedPackage()&&!updateAction('reveal-export'),'late picker result leaked into a new page');
 updateAction('export-update').click();await settle();
 assert(pendingExport.pageId&&pendingExport.pageId!==stale.pageId,'page id was reused');
 pendingExport.resolve(false);await settle();
 assert(!savedPackage()&&!updateAction('reveal-export'),'canceled picker reported success');
 updateAction('export-update').click();await settle();
 exportedPage=pendingExport.pageId;
 pendingExport.resolve(true);await settle();
 assert(savedPackage()&&!updateAction('reveal-export'),'assumed a reveal grant');
 await snapshot({can_reveal_export:true});
 updateAction('reveal-export').click();await settle();
 assert(revealedPage===exportedPage,'reveal targeted a different page');
 failReveal=true;updateAction('reveal-export').click();await settle();
 assert(!updateAction('reveal-export')&&hasText('Unable to open the folder','无法打开目录'),'stale export retained its reveal action');
 assert(body.scrollWidth<=body.clientWidth+1,'manual installation actions overflow');
 dialog.querySelector('.settings-close').click();await settle();
 assert(!document.querySelector('.settings-dialog'),'close failed');
 assert(document.activeElement===settings,'focus not restored '+document.activeElement?.className);
 assert(releasedPages.includes(revealedPage),'export was not released on settings close');
 view().click();await settle();
 assert(document.querySelector('[data-page=updates]')&&!document.querySelector('[data-action=reveal-export]')&&!installRequests,'view did not safely open a fresh update page');
 document.querySelector('.settings-close').click();await settle();
 await snapshot({phase:'available',wait_reason:'metered',network:'metered',install_method:'system',install_block_reason:null,can_export:false,can_download:true,package_verified:false,catalog_verified:true,candidate});
 assert(settings.classList.contains('update-badge'),'missing badge');
 settings.click();await settle();
 assert(document.querySelector('[data-page=updates]'),'badge did not route to updates');
 document.querySelector('.settings-close').click();await settle();
 await snapshot({phase:'ready',can_install:true,can_export:true,can_download:false,package_verified:true,operation_pending:true});
 assert(!restart(),'offered installation before command finished');
 await snapshot({operation_pending:false});
 assert(restart()?.textContent.includes('1.1.0'),'missing verified update');
 await emit('memo-update',JSON.stringify({...status,phase:'idle',revision:1}));await settle();
 assert(restart(),'older event replaced ready state');
 restart().click();restart().click();await settle();
 assert(installRequests===1&&installerCalls===1&&finishInstall,'duplicate or invalid install');
 await emit('memo-lifecycle',{id:14});await settle();assert(lifecycleRejected,'pending close not rejected');
 finishInstall();await settle();assert(released===1&&restart()&&!restart().disabled,'failed handoff left gate held');
 document.querySelector('.restart-bar button:not([data-action])').click();await settle();
 const install=document.querySelector('[data-action="install-update"]');
 assert(install&&!install.disabled,'settings installation not available');
 install.click();await settle();
 assert(installRequests===2&&installerCalls===2&&document.querySelector('.settings-dialog').inert,'settings and workspace must share the same gate');
 finishInstall();await settle();
 assert(released===2&&!document.querySelector('.settings-dialog').inert,'settings did not recover after install failure');
 document.querySelector('.settings-close').click();await settle();
 await snapshot({catalog_verified:false,phase:'failed'});
 assert(!restart(),'invalid installation available');
 assert(errors.length===0,'runtime errors: '+errors.join(','));
 window.parent.document.body.dataset.settingsResult='PASS';window.parent.document.body.dataset.heights=heights.join(',');
}catch(e){window.parent.document.body.dataset.settingsResult='FAIL';window.parent.document.body.dataset.failure=e.message;}
`;
const bundle = await build({
  root,
  plugins: [
    {
      name: 'settings-fixture',
      resolveId(id) {
        if (id === 'virtual:settings-fixture') return id;
      },
      load(id) {
        if (id === 'virtual:settings-fixture') return probe;
      },
    },
  ],
  build: {
    write: false,
    rollupOptions: { input: 'virtual:settings-fixture', output: { entryFileNames: 'probe.js' } },
  },
});
const outputs = new Map(bundle.output.map((x) => ['/' + x.fileName, x]));
const css = bundle.output
  .filter((x) => x.fileName.endsWith('.css'))
  .map((x) => `<link rel="stylesheet" href="/${x.fileName}">`)
  .join('');
const server = createServer((req, res) => {
  // The browser's outer-window size can include chrome. The application
  // under test always runs in a frame with the exact requested CSS viewport.
  const size = req.url?.match(/^\/__settings_viewport\/(\d{3,4}),(\d{3,4})$/);
  if (size) {
    res.setHeader('Content-Type', 'text/html; charset=utf-8');
    res.end(
      `<!doctype html><body style="margin:0"><iframe width="${size[1]}" height="${size[2]}" style="border:0;display:block" src="/__settings_regression"></iframe></body>`,
    );
    return;
  }
  if (req.url === '/__settings_regression') {
    res.setHeader('Content-Type', 'text/html; charset=utf-8');
    res.end(
      `<html><head>${css}</head><body><div id="app"></div><script type="module" src="/probe.js"></script></body></html>`,
    );
    return;
  }
  const item = outputs.get(req.url);
  if (!item) {
    res.writeHead(404);
    res.end();
    return;
  }
  res.setHeader(
    'Content-Type',
    item.fileName.endsWith('.css')
      ? 'text/css; charset=utf-8'
      : 'application/javascript; charset=utf-8',
  );
  res.end(item.type === 'chunk' ? item.code : item.source);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
try {
  const url = `http://127.0.0.1:${server.address().port}/__settings_viewport`;
  await mkdir(path.join(root, '../.local'), { recursive: true });
  for (const size of ['800,560', '829,640', '830,640', '1220,800']) {
    const directory = await mkdtemp(path.join(root, '../.local/settings-browser-'));
    try {
      const args = [
        '--headless=new',
        '--no-first-run',
        '--disable-gpu',
        '--disable-extensions',
        `--user-data-dir=${directory}`,
        `--window-size=${Number(size.split(',')[0]) + 80},${Number(size.split(',')[1]) + 140}`,
        '--lang=en-US',
        '--accept-lang=en-US',
        '--virtual-time-budget=15000',
        '--dump-dom',
        `${url}/${size}`,
      ];
      const output = await new Promise((resolve, reject) => {
        const child = spawn(browser, args);
        let stdout = '';
        let stderr = '';
        child.stdout.on('data', (b) => {
          stdout += b;
        });
        child.stderr.on('data', (b) => {
          stderr += b;
        });
        const timer = setTimeout(() => {
          child.kill();
          reject(new Error('browser timeout'));
        }, 45000);
        child.on('error', reject);
        child.on('close', (code) => {
          clearTimeout(timer);
          if (code === 0) resolve(stdout);
          else reject(new Error('browser exit ' + code + ' ' + stderr.slice(-300)));
        });
      });
      await writeFile(path.join(root, '../.local/settings-last-dom.html'), output);
      if (!output.includes('data-settings-result="PASS"'))
        throw new Error(
          size + ': ' + (output.match(/data-failure="([^"]*)"/)?.[1] || 'probe did not complete'),
        );
      console.log(
        'PASS real settings components: ' +
          size +
          '; long devices, stable height, repeated info/Escape, preference isolation, focus, accessibility, DEB actions and export lifetime',
      );
    } finally {
      await cleanupProfile(directory);
    }
  }
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  await new Promise((r) => server.close(r));
}
process.exit(process.exitCode || 0);
