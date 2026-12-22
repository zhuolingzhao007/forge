import fs from "node:fs";
const checks = [["src/types.txt","TYPE=widget"],["src/impl.txt","IMPL=widget"]];
let ok = true;
for (const [p, want] of checks) {
  try { const got = fs.readFileSync(p,"utf8").trim(); if (got !== want) { console.error(p+" mismatch: "+JSON.stringify(got)); ok = false; } }
  catch (e) { console.error("missing "+p); ok = false; }
}
process.exit(ok ? 0 : 1);
