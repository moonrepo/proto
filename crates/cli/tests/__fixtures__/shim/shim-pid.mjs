import fs from "node:fs";

// Keep running until killed
setInterval(() => {}, 1000);

fs.writeFileSync(process.argv[2], String(process.pid));
