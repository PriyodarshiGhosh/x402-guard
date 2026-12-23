export const dashboardHtml = String.raw`<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="color-scheme" content="light">
  <title>Spend overview · x402-guard</title>
  <style>
    :root{font-family:Inter,-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;color:#19251f;background:#f5f7f4;font-synthesis:none;text-rendering:optimizeLegibility}*{box-sizing:border-box}body{margin:0}.shell{max-width:1240px;margin:auto;padding:34px 28px 60px}.top{display:flex;justify-content:space-between;align-items:center;gap:18px;margin-bottom:34px}.brand{display:flex;align-items:center;gap:12px}.mark{width:42px;height:42px;border-radius:14px;background:#153d31;color:#fff;display:grid;place-items:center;font-size:20px;font-weight:750}.brand-name{font-weight:750;letter-spacing:-.03em}.brand-sub{font-size:12px;color:#6e7a73;margin-top:3px}.local{padding:7px 11px;border:1px solid #d9e1dc;border-radius:99px;color:#52655b;font-size:12px;background:white}.title-row{display:flex;align-items:end;justify-content:space-between;gap:18px;margin-bottom:22px}.eyebrow{text-transform:uppercase;letter-spacing:.12em;color:#678276;font-size:11px;font-weight:700;margin:0 0 8px}.title-row h1{font-size:clamp(27px,4vw,38px);letter-spacing:-.045em;margin:0}.subtitle{color:#68756d;margin:9px 0 0;font-size:14px}.actions{display:flex;gap:9px;align-items:center}.btn{border:1px solid #d5ded8;background:white;color:#223a2f;border-radius:10px;padding:10px 14px;font:600 13px inherit;text-decoration:none;cursor:pointer}.btn:hover{background:#edf2ee}.btn.primary{background:#153d31;border-color:#153d31;color:#fff}.cards{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:14px;margin:26px 0}.card{background:#fff;border:1px solid #e1e8e3;border-radius:16px;padding:18px 19px;box-shadow:0 2px 8px #183b2c08}.card-label{font-size:12px;color:#718078}.card-value{font-size:28px;letter-spacing:-.04em;font-weight:700;margin-top:10px}.card-note{font-size:11px;color:#829087;margin-top:5px}.panel{background:#fff;border:1px solid #e1e8e3;border-radius:16px;overflow:hidden}.panel-head{padding:17px 19px;border-bottom:1px solid #e8ede9;display:flex;justify-content:space-between;align-items:center;gap:14px}.panel-head h2{margin:0;font-size:15px;letter-spacing:-.02em}.filters{display:flex;gap:9px}.input,select{border:1px solid #dce4df;background:#fff;color:#26372d;border-radius:9px;padding:9px 11px;font:13px inherit;min-width:130px}.input{width:230px}.table-wrap{overflow-x:auto}table{border-collapse:collapse;width:100%;min-width:790px;text-align:left}th{padding:11px 16px;color:#77847c;font-size:10px;text-transform:uppercase;letter-spacing:.1em;background:#fafbfa;font-weight:700}td{padding:14px 16px;border-top:1px solid #eff2ef;font-size:12px;vertical-align:middle}tr:hover td{background:#fbfcfb}.amount{font-variant-numeric:tabular-nums;font-weight:650}.badge{display:inline-flex;align-items:center;gap:6px;padding:5px 8px;border-radius:99px;font-size:10px;font-weight:700;text-transform:uppercase;letter-spacing:.04em}.badge:before{content:"";width:6px;height:6px;border-radius:50%;background:currentColor}.settled{background:#e8f5ed;color:#24734a}.blocked,.denied,.failed{background:#fff0ed;color:#a33e2d}.reserved{background:#fff5df;color:#966b12}.agent{font-weight:650;color:#27372e}.muted{display:block;color:#829087;font-size:11px;margin-top:4px}.resource{max-width:230px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:#52665a}.tx{font:11px ui-monospace,SFMono-Regular,Menlo,monospace;color:#28654f;text-decoration:none}.tx:hover{text-decoration:underline}.empty{padding:48px 20px;text-align:center;color:#748078;font-size:13px}.error{display:none;padding:11px 14px;background:#fff0ed;color:#8e3427;margin:12px 18px 0;border-radius:9px;font-size:12px}.foot{margin:16px 2px;color:#859188;font-size:11px;display:flex;justify-content:space-between;gap:16px}.dialog{border:0;border-radius:16px;padding:0;width:min(610px,calc(100vw - 28px));box-shadow:0 22px 80px #10271e44}.dialog::backdrop{background:#10271e80}.dialog-head{padding:18px 20px;display:flex;justify-content:space-between;align-items:center;border-bottom:1px solid #e7ece8}.dialog-head strong{font-size:15px}.close{border:0;background:#f0f3f0;border-radius:8px;padding:7px 10px;cursor:pointer}.detail-grid{padding:8px 20px 20px;display:grid;grid-template-columns:135px 1fr;gap:0 14px}.detail-grid dt,.detail-grid dd{margin:0;padding:10px 0;border-bottom:1px solid #eff2ef;font-size:12px;overflow-wrap:anywhere}.detail-grid dt{color:#718078}.detail-grid dd{color:#22352a}.detail-grid .mono{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:11px}
    .work-grid{display:grid;grid-template-columns:minmax(0,1.15fr) minmax(280px,.85fr);gap:14px;margin:24px 0}.work-card{background:#fff;border:1px solid #e1e8e3;border-radius:16px;padding:19px;box-shadow:0 2px 8px #183b2c08}.work-card h2{font-size:15px;margin:0}.work-copy{color:#748078;font-size:12px;line-height:1.5;margin:7px 0 16px}.pay-form{display:grid;grid-template-columns:1fr 1fr;gap:10px}.field{display:flex;flex-direction:column;gap:6px}.field.full{grid-column:1/-1}.field label{font-size:11px;color:#627168;font-weight:650}.field input{width:100%;border:1px solid #dce4df;border-radius:9px;padding:10px 11px;font:13px inherit;color:#22372b}.field input:focus,.input:focus,select:focus{outline:3px solid #cce8d7;border-color:#568c70}.form-foot{grid-column:1/-1;display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:3px}.wallet-note{font-size:10px;color:#839087}.pay-result{display:none;margin-top:14px;background:#f4f7f4;border-radius:10px;padding:12px;font-size:12px;line-height:1.55;overflow-wrap:anywhere}.pay-result strong{display:block;margin-bottom:4px}.pay-result pre{white-space:pre-wrap;font:11px ui-monospace,SFMono-Regular,Menlo,monospace;margin:7px 0 0;max-height:150px;overflow:auto}.pay-result.error-result{background:#fff1ee;color:#8f392d}.approval-list{display:flex;flex-direction:column;gap:10px}.approval-item{background:#f7f9f7;border:1px solid #e8ede9;border-radius:11px;padding:12px}.approval-item pre{white-space:pre-wrap;font:11px ui-monospace,SFMono-Regular,Menlo,monospace;margin:0 0 8px;max-height:160px;overflow:auto}.approval-expiry{font-size:10px;color:#758279;margin-bottom:10px}.approval-actions{display:flex;gap:8px}.approve-btn,.deny-btn{border:0;border-radius:8px;padding:8px 12px;font:650 11px inherit;cursor:pointer}.approve-btn{background:#176b45;color:#fff}.deny-btn{background:#fff0ed;color:#96392b}.small-empty{font-size:12px;color:#78857d;padding:13px 2px}.approval-hint{font-size:10px;color:#839087;margin:13px 0 0;line-height:1.5}
    @media(max-width:760px){.shell{padding:22px 14px 40px}.top{margin-bottom:26px}.title-row{align-items:flex-start;flex-direction:column}.cards{grid-template-columns:repeat(2,minmax(0,1fr));gap:10px}.card{padding:14px}.card-value{font-size:24px}.panel-head{align-items:flex-start;flex-direction:column}.filters{width:100%}.input{flex:1;width:auto;min-width:0}.foot{flex-direction:column}.local{white-space:nowrap}.work-grid{grid-template-columns:1fr}.form-foot{align-items:flex-start;flex-direction:column}}
  </style>
</head>
<body>
  <main class="shell">
    <header class="top"><div class="brand"><div class="mark">$</div><div><div class="brand-name">x402-guard</div><div class="brand-sub">Agent payment safety</div></div></div><div class="local">●&nbsp; Guarded ledger</div></header>
    <section class="title-row"><div><p class="eyebrow">Activity</p><h1>Spend overview</h1><p class="subtitle">A live view of guarded payments and receipts.</p></div><div class="actions"><button class="btn" id="refresh">Refresh</button><a class="btn primary" href="/dashboard/api/receipts.csv">Export CSV</a></div></section>
    <section class="work-grid" aria-label="Payment controls">
      <article class="work-card"><h2>Make a test payment</h2><p class="work-copy">Send one paid HTTP request through the guard. The wallet key stays on this machine and never enters the page.</p>
        <form class="pay-form" id="pay-form">
          <div class="field full"><label for="pay-url">Paid API URL</label><input id="pay-url" name="url" type="url" value="http://localhost:4021/paid" required></div>
          <div class="field"><label for="pay-agent">Agent ID</label><input id="pay-agent" name="agent_id" value="demo-agent"></div>
          <div class="field"><label for="pay-task">Task ID</label><input id="pay-task" name="task_id" value="dashboard-demo"></div>
          <div class="field"><label for="pay-customer">Customer ID</label><input id="pay-customer" name="customer_id" value="demo-customer"></div>
          <div class="form-foot"><button class="btn primary" id="pay-submit" type="submit">Check and pay</button><span class="wallet-note">Base Sepolia test USDC · policy checked before signing</span></div>
        </form><div class="pay-result" id="pay-result" role="status"></div>
      </article>
      <article class="work-card"><h2>Human approvals</h2><p class="work-copy">First-time vendors and unusual price jumps pause here for review.</p><div class="approval-list" id="approval-list"><div class="small-empty">Checking for pending approvals…</div></div><p class="approval-hint" id="approval-hint">Loading approval settings…</p></article>
    </section>
    <section class="cards" aria-label="Ledger summary">
      <article class="card"><div class="card-label">Settled spend · 24 hours</div><div class="card-value" id="settled">—</div><div class="card-note">Successful payments recorded</div></article>
      <article class="card"><div class="card-label">Pending amount</div><div class="card-value" id="pending">—</div><div class="card-note">Reserved while a payment completes</div></article>
      <article class="card"><div class="card-label">Blocked · 24 hours</div><div class="card-value" id="blocked">—</div><div class="card-note">Denied by policy or a person</div></article>
      <article class="card"><div class="card-label">Ledger entries</div><div class="card-value" id="entries">—</div><div class="card-note">All payment attempts recorded</div></article>
    </section>
    <section class="panel"><div class="panel-head"><h2>Recent payment attempts</h2><div class="filters"><input class="input" id="search" type="search" placeholder="Search agent, task, customer…" aria-label="Search ledger"><select id="status" aria-label="Filter by status"><option value="all">All statuses</option><option value="settled">Settled</option><option value="reserved">Pending</option><option value="blocked">Blocked</option><option value="denied">Denied</option><option value="failed">Failed</option></select></div></div><div class="error" id="error" role="alert"></div><div class="table-wrap"><table><thead><tr><th>Status</th><th>Amount</th><th>Agent / task / customer</th><th>Resource</th><th>Time</th><th>Receipt</th></tr></thead><tbody id="rows"></tbody></table><div class="empty" id="empty" hidden>No matching payment attempts yet.</div></div></section>
    <footer class="foot"><span>Payment records are scoped to this environment.</span><span id="updated">Waiting for ledger…</span></footer>
  </main>
  <dialog class="dialog" id="detail"><div class="dialog-head"><strong>Payment receipt</strong><button class="close" id="close" aria-label="Close details">Close</button></div><dl class="detail-grid" id="detail-body"></dl></dialog>
  <script>
    const byId = (id) => document.getElementById(id);
    const esc = (value) => String(value ?? "—").replace(/[&<>"']/g, (c) => ({"&":"&amp;","<":"&lt;",">":"&gt;","\"":"&quot;","'":"&#39;"}[c]));
    const usd = (value) => new Intl.NumberFormat(undefined,{style:"currency",currency:"USD",minimumFractionDigits:4,maximumFractionDigits:4}).format(Number(value||0));
    const date = (value) => value ? new Date(Number(value)).toLocaleString() : "—";
    let entries = [];
    async function load(){
      const error = byId("error"); error.style.display="none";
      const params = new URLSearchParams({status:byId("status").value,search:byId("search").value});
      try {
        const [summaryResponse, rowsResponse] = await Promise.all([fetch("/dashboard/api/summary",{cache:"no-store"}),fetch(\`/dashboard/api/payments?\${params}\`,{cache:"no-store"})]);
        if(!summaryResponse.ok||!rowsResponse.ok) throw new Error("Could not read the local ledger.");
        const [summary, result] = await Promise.all([summaryResponse.json(),rowsResponse.json()]);
        byId("settled").textContent=usd(summary.settledSpend24h); byId("pending").textContent=usd(summary.pendingAmount); byId("blocked").textContent=String(summary.blocked24h); byId("entries").textContent=String(summary.totalEntries);
        entries=result.rows; render(entries); byId("updated").textContent=\`Updated \${new Date().toLocaleTimeString()}\`;
      } catch(e) { error.textContent=e.message||"Ledger unavailable."; error.style.display="block"; }
      await loadApprovals();
    }
    function render(rows){
      const body=byId("rows"); byId("empty").hidden=rows.length!==0;
      body.innerHTML=rows.map((row)=>\`<tr><td><span class="badge \${esc(row.status)}">\${esc(row.status)}</span></td><td class="amount">\${usd(row.amount_usd)}</td><td><span class="agent">\${esc(row.agent_id)}</span><span class="muted">\${esc(row.task_id)} · \${esc(row.customer_id)}</span></td><td><div class="resource" title="\${esc(row.resource_url)}">\${esc(row.resource_url)}</div></td><td>\${esc(date(row.created_at))}</td><td><button class="btn" data-detail="\${esc(row.id)}">Details</button></td></tr>\`).join("");
      body.querySelectorAll("[data-detail]").forEach((button)=>button.addEventListener("click",()=>showDetail(entries.find((item)=>String(item.id)===button.dataset.detail))));
    }
    function showDetail(row){
      if(!row)return;
      const fields=[["Status",row.status],["Amount",\`\${usd(row.amount_usd)} USDC\`],["Agent",row.agent_id],["Task",row.task_id],["Customer",row.customer_id],["Resource",row.resource_url],["Recipient",row.pay_to],["Network",row.network],["Created",date(row.created_at)],["Finalized",date(row.finalized_at)],["Reason",row.reason],["Transaction",row.tx_hash]];
      byId("detail-body").innerHTML=fields.map(([label,value])=>\`<dt>\${esc(label)}</dt><dd class="\${label==="Transaction"||label==="Recipient"?"mono":""}">\${esc(value)}</dd>\`).join("");
      byId("detail").showModal();
    }
    let pendingApprovals=[]; let approvalReviewMode=false;
    async function loadApprovals(){
      const holder=byId("approval-list");
      try {
        const response=await fetch("/dashboard/api/approvals",{cache:"no-store"});
        if(!response.ok)throw new Error("Approval inbox unavailable.");
        const result=await response.json(); pendingApprovals=result.approvals; approvalReviewMode=Boolean(result.canDecide);
        byId("approval-hint").textContent=approvalReviewMode?"Each decision requires an operator email with tenant access and the separate approval review token.":"The approval inbox is read-only in this mode.";
        if(!pendingApprovals.length){holder.innerHTML='<div class="small-empty">No payment is waiting for approval.</div>';return;}
        holder.innerHTML=pendingApprovals.map((item,index)=>\`<article class="approval-item"><pre>\${esc(item.details)}</pre><div class="approval-expiry">Expires \${esc(date(item.expiresAt))}</div>\${result.canDecide?\`<div class="approval-actions"><button class="approve-btn" data-approval="\${index}" data-choice="yes">Approve payment</button><button class="deny-btn" data-approval="\${index}" data-choice="no">Deny</button></div>\`:'<div class="approval-expiry">Review with your tenant operator using the approval_admin command.</div>'}</article>\`).join("");
        if(result.canDecide)holder.querySelectorAll("[data-approval]").forEach((button)=>button.addEventListener("click",()=>decideApproval(Number(button.dataset.approval),button.dataset.choice==="yes")));
      } catch(e){holder.innerHTML=\`<div class="small-empty">\${esc(e.message||"Approval inbox unavailable.")}</div>\`;}
    }
    async function decideApproval(index,approved){
      const item=pendingApprovals[index]; if(!item)return;
      const buttons=byId("approval-list").querySelectorAll("button");buttons.forEach((button)=>button.disabled=true);
      try{
        let decision;
        if(approvalReviewMode){
          const operatorEmail=window.prompt("Tenant operator email:"); if(!operatorEmail)return;
          const reviewToken=window.prompt("Approval review token:"); if(!reviewToken)return;
          decision={operatorEmail,reviewToken,approved};
        } else decision={token:item.token,approved};
        const response=await fetch(\`/dashboard/api/approvals/\${encodeURIComponent(item.id)}\`,{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(decision)});
        const result=await response.json(); if(!response.ok)throw new Error(result.error||"Decision could not be submitted.");
        await load();
      }catch(e){const holder=byId("approval-list");holder.innerHTML=\`<div class="small-empty">\${esc(e.message||"Decision could not be submitted.")}</div>\`;}
    }
    byId("pay-form").addEventListener("submit",async(event)=>{
      event.preventDefault();const button=byId("pay-submit"),output=byId("pay-result");button.disabled=true;button.textContent="Checking policy…";output.style.display="block";output.className="pay-result";output.textContent="Sending request through the local payment guard. If approval is needed, review it in the Human approvals panel.";
      const form=new FormData(event.currentTarget);const payload={url:form.get("url"),agent_id:form.get("agent_id"),task_id:form.get("task_id"),customer_id:form.get("customer_id")};
      try{
        const response=await fetch("/dashboard/api/pay",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(payload)});const result=await response.json();
        if(!response.ok){output.className="pay-result error-result";output.innerHTML=\`<strong>\${esc(result.status||"Payment blocked")}</strong>\${esc(result.reason||result.error||"Request failed closed.")}</span>\`;}
        else {const tx=result.receipt?.transaction;output.className="pay-result";output.innerHTML=\`<strong>HTTP \${esc(result.httpStatus)} · \${result.receipt?.success?"settled":"response received"}</strong>\${tx?\`<a class="tx" target="_blank" rel="noreferrer" href="https://sepolia.basescan.org/tx/\${encodeURIComponent(tx)}">View testnet transaction ↗</a>\`:""}\${result.body?\`<pre>\${esc(result.body)}</pre>\`:""}\`;}
      }catch(e){output.className="pay-result error-result";output.textContent=e.message||"Payment request failed.";}
      finally{button.disabled=false;button.textContent="Check and pay";await load();}
    });
    byId("status").addEventListener("change",load); byId("refresh").addEventListener("click",load); byId("close").addEventListener("click",()=>byId("detail").close());
    byId("search").addEventListener("input",()=>{clearTimeout(window.searchTimer);window.searchTimer=setTimeout(load,180)});
    load(); setInterval(load,2000);
  </script>
</body>
</html>`.replaceAll("\\`", "`").replaceAll("\\${", "${");
