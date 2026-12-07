/* sheets-app.js — Help sheet and the ?sheet=name deep link. Every other app sheet lives in sheets-money.js / sheets-m3.js / sheets-remote.js. */
(() => {
const PF = window.PF; if (!PF) return;
const { $, $$, E, S, F, sheet, toast } = PF;

F.help = () => sheet.open({ title: tr("Help"), body: `<div class="list-rows"><button class="lrow lrow--chev" data-h="how"><span>${tr("How it works")}</span><span></span></button><button class="lrow lrow--chev" data-h="logs"><span>${tr("View logs")}</span><span></span></button><button class="lrow lrow--chev" data-h="gh"><span>${tr("Report a problem on GitHub")}</span><span></span></button></div><p class="hint hint--sm">${tr("There is no paid support: Profito is open source and kept up by its community.")}</p>`,
  mount: (b) => $$("[data-h]", b).forEach((x) => x.onclick = () => ({ how: F.how, logs: F.logs, gh: () => toast(tr("GitHub opens in your browser")) })[x.dataset.h]()) });

/* ?sheet=name opens a sheet directly (review + deep links) */
PF.openSheet = (n) => ({ welcome: () => F.setup(1), add: () => F.add(), usage: F.usage, wallet: F.wallet, phrase: () => F.phrase(), pair: () => F.pair(), adv: F.adv, traders: F.traders, logs: F.logs, rpc: F.rpc,
  withdraw: () => F.withdraw(), sellwithdraw: F.sellWithdraw, cash: F.cash, sellall: F.sellAll, sellcoin: () => F.sellCoin(E.positions[0] && E.positions[0].id), control: F.control, moves: () => F.moves(),
  receipt: () => F.receipt(S.moves[0]), trade: () => F.trade(E.closed[0]), stats: F.stats, help: F.help, how: F.how }[n] || (() => {}))();
})();
