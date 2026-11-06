-- Example application error handling, not part of the schema library.
return function(main)
  local scenario = arg[1] or "config"
  local known = {config=true, callback=true, ["bad-config"]=true,
                 ["bad-callback"]=true, limit=true}
  if arg[2] or not known[scenario] then
    io.stderr:write("usage: lua run.lua [config|callback|bad-config|bad-callback|limit]\n")
    os.exit(2)
  end
  local ok, report = pcall(main, scenario)
  if not ok then
    local diagnostic = require("finocchio.schema.diagnostic")
    io.stderr:write(diagnostic.format(report, {args={[1]="config", [2]="visitor"}}), "\n")
    os.exit(1)
  end
end
