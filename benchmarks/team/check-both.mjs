import fs from "node:fs";
const checks = [["src/a.txt","alpha"],["src/b.txt","beta"]];
let ok = true;
for (const [p, want] of checks) {
  try { const got = fs.readFileSync(p,"utf8").trim(); if (got !== want) { console.error(p+" mismatch: "+JSON.stringify(got)); ok = false; } }
  catch (e) { console.error("missing "+p); ok = false; }
}
process.exit(ok ? 0 : 1);
