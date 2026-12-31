--!strict
-- fino: script
local yaml = require("@fino/yaml")

type Step = {name: string, run: string?}
type Workflow = {name: string, on: {string}, env: {[string]: string}, steps: {Step}}

local source = [[
# Comments are not kept.
name: test
on: [push]
env: {}
steps:
  - name: check
    run: |
      cargo fmt --check
      cargo test
]]
local workflow = (yaml.decode(source) :: any) :: Workflow
workflow.env.RELEASED = "2026-12-30"
workflow.env.DEBUG = "no"
table.insert(workflow.steps, {name = "done"})

local text = yaml.encode(workflow)
assert(text == [[
env:
  DEBUG: "no"
  RELEASED: "2026-12-30"
name: test
"on":
  - push
steps:
  - name: check
    run: |
      cargo fmt --check
      cargo test
  - name: done
]])
local again = (yaml.decode(text) :: any) :: Workflow
assert(again.env.DEBUG == "no" and again.steps[1].run == workflow.steps[1].run)

local tags: {string} = {}
assert(yaml.encode({list = yaml.array(tags), map = {}, none = yaml.null}) == "list: []\nmap: {}\nnone: null\n")

local result = "changed configuration, quoted text, empty list and null"
print(result)
return result
