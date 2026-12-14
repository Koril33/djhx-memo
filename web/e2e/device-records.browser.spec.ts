import { expect, test } from '@playwright/test';
import { authenticate, testContextOptions, writeHeaders, status, type Session } from './support';

test('removes a revoked device record through settings and rejects an active target', async ({page, context, browser})=>{
  const actor = await authenticate(context);
  const peer = await browser.newContext(testContextOptions());
  try {
    const target = await authenticate(peer);
    status(await context.request.delete(`/web-api/v1/devices/${target.device_id}/record`,{headers:writeHeaders(actor)}),409);
    status(await context.request.delete(`/web-api/v1/devices/${target.device_id}`,{headers:writeHeaders(actor)}),204);
    await page.goto('/app/');
    await expect(page.getByTestId('new-note')).toBeVisible();
    await page.getByTestId('account-settings').click();
    await page.getByTestId('account-open').click();
    await page.getByTestId('devices-tab').click();
    const row=page.getByTestId('device-list').locator('li').filter({hasText:'Isolated browser test'}).filter({has:page.getByRole('button',{name:'Remove record',exact:true})});
    // Other tests may have left revoked rows; locate this session by its API index.
    const response=await context.request.get('/web-api/v1/devices',{headers:{'X-Memo-Web-Session':actor.session_tag,'X-Memo-Protocol':'2'}});
    status(response,200);
    const devices=(await response.json()).devices as {id:string;name:string}[];
    const index=devices.findIndex(d=>d.id===target.device_id);
    const targetRow=page.getByTestId('device-list').locator('li').nth(index);
    await expect(row.first()).toBeVisible();
    page.once('dialog',dialog=>dialog.accept());
    const receipt=page.waitForResponse(r=>r.request().method()==='DELETE'&&r.url().endsWith(`/v1/devices/${target.device_id}/record`));
    await targetRow.getByRole('button',{name:'Remove record',exact:true}).click();
    expect((await receipt).status()).toBe(204);
    await expect(page.getByTestId('device-list').locator('li')).toHaveCount(devices.length-1);
    status(await context.request.delete(`/web-api/v1/devices/${target.device_id}/record`,{headers:writeHeaders(actor)}),204);
    const live=await context.request.get('/web-api/session');status(live,200);expect(((await live.json()) as Session).device_id).toBe(actor.device_id);
  } finally {await peer.close();}
});
