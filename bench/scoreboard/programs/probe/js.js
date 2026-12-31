console.log("version=" + Object.entries(process.versions).filter(([k]) => ["bun", "node", "v8", "webkit"].includes(k)).map(([k, v]) => k + "_" + v).join(","));
