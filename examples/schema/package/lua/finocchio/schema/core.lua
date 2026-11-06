local handles = setmetatable({}, {__mode = "k"})
local registries = setmetatable({}, {__mode = "k"})
local primitives = {string = true, boolean = true, number = true, integer = true, ["nil"] = true, ["function"] = true}
local token_limit = 1024
local arity_limit = 128
local function copy(value)
  if (type(value) == "table") then
    local result = {}
    for key, child in next, value do
      result[key] = copy(child)
    end
    return result
  else
    return value
  end
end
local function at(path, key)
  local result = {}
  for i = 1, #path do
    result[i] = path[i]
  end
  table.insert(result, key)
  return result
end
local function raise(kind, code, path)
  local function _2_(e)
    return (e.kind .. ": " .. e.code)
  end
  return error(setmetatable({kind = kind, code = code, path = copy(path)}, {__tostring = _2_}), 0)
end
local function bad_definition(code, path)
  return raise("schema-definition", code, path)
end
local function finite_3f(value)
  return ((type(value) == "number") and (value == value) and (value < math.huge) and (value > ( - math.huge)))
end
local function integer_3f(value)
  return (finite_3f(value) and ((value % 1) == 0))
end
local function step(context, path)
  context["work"] = (context.work + 1)
  if (context.work > context.limits["max-work"]) then
    return raise(context["limit-kind"], "max-work", path)
  else
    return nil
  end
end
local function check_depth(context, depth, path)
  if (depth > context.limits["max-depth"]) then
    return raise(context["limit-kind"], "max-depth", path)
  else
    return nil
  end
end
local function dense_length(value, context, path)
  if (type(value) ~= "table") then
    bad_definition("expected-sequence", path)
  else
  end
  local count = 0
  for key, _ in next, value do
    step(context, path)
    if not (integer_3f(key) and (key > 0)) then
      bad_definition("invalid-sequence-key", path)
    else
    end
    count = (count + 1)
  end
  for i = 1, count do
    step(context, path)
    if (rawget(value, i) == nil) then
      bad_definition("sequence-hole", path)
    else
    end
  end
  return count
end
local function check_options(options, allowed, context, path)
  if (type(options) ~= "table") then
    bad_definition("expected-options", path)
  else
  end
  for key, _ in next, options do
    step(context, path)
    if not rawget(allowed, key) then
      bad_definition("unknown-option", path)
    else
    end
  end
  return nil
end
local function read_limits(options)
  local limits = {["max-depth"] = 32, ["max-work"] = 10000, ["max-problems"] = 64}
  local ceilings = {["max-depth"] = 64, ["max-work"] = 100000, ["max-problems"] = 128}
  if (options ~= nil) then
    if (type(options) ~= "table") then
      bad_definition("expected-options", {})
    else
    end
    for key, value in next, options do
      if (key ~= "registry") then
        local ceiling = rawget(ceilings, key)
        if (ceiling == nil) then
          bad_definition("unknown-option", {})
        else
        end
        if not (integer_3f(value) and (value >= 1) and (value <= ceiling)) then
          bad_definition("invalid-limit", {key})
        else
        end
        limits[key] = value
      else
      end
    end
  else
  end
  return limits
end
local function check_name(name, path)
  if ((type(name) ~= "string") or (name == "")) then
    bad_definition("expected-reference-name", path)
  else
  end
  if (#name > token_limit) then
    return raise("schema-definition-limit", "max-token-bytes", path)
  else
    return nil
  end
end
local function compile_node(input, context, depth, path)
  step(context, path)
  check_depth(context, depth, path)
  local existing = ((type(input) == "table") and rawget(handles, input))
  if (existing and existing.registry) then
    if context["building-registry"] then
      bad_definition("scoped-handle-in-registry", path)
    else
    end
    if (context.registry and not rawequal(context.registry, existing.registry)) then
      bad_definition("registry-conflict", path)
    else
    end
    context["registry"] = existing.registry
  else
  end
  local form
  if existing then
    form = existing.node.form
  else
    form = input
  end
  if (type(form) == "string") then
    if not rawget(primitives, form) then
      bad_definition("unknown-schema", path)
    else
    end
    return {kind = form, form = form}
  else
    if (type(form) ~= "table") then
      bad_definition("expected-schema", path)
    else
    end
    if rawget(context.active, form) then
      bad_definition("cyclic-definition", path)
    else
    end
    context.active[form] = true
    local form_count = dense_length(form, context, path)
    local tag = rawget(form, 1)
    local node
    if ((tag == "string") or (tag == "integer")) then
      if (form_count ~= 2) then
        bad_definition("invalid-form", path)
      else
      end
      local options = rawget(form, 2)
      local allowed
      if (tag == "string") then
        allowed = {["min-length"] = true}
      else
        allowed = {min = true, max = true}
      end
      check_options(options, allowed, context, at(path, 2))
      local normalized = {}
      for key, value in next, options do
        local _26_
        if (tag == "string") then
          _26_ = (integer_3f(value) and (value >= 0))
        else
          _26_ = integer_3f(value)
        end
        if not _26_ then
          bad_definition("invalid-bound", at(at(path, 2), key))
        else
        end
        normalized[key] = value
      end
      local minimum = rawget(normalized, "min")
      local maximum = rawget(normalized, "max")
      if (minimum and maximum and (minimum > maximum)) then
        bad_definition("inverted-bounds", at(path, 2))
      else
      end
      node = {kind = tag, options = normalized, form = {tag, normalized}}
    elseif (tag == "enum") then
      if (form_count < 2) then
        bad_definition("empty-enum", path)
      else
      end
      local members = {}
      local normalized = {"enum"}
      for i = 2, form_count do
        step(context, path)
        local value = rawget(form, i)
        local kind = type(value)
        if not ((kind == "string") or (kind == "boolean") or finite_3f(value)) then
          bad_definition("invalid-enum-value", at(path, i))
        else
        end
        if ((kind == "string") and (#value > token_limit)) then
          raise("schema-definition-limit", "max-token-bytes", at(path, i))
        else
        end
        if rawget(members, value) then
          bad_definition("duplicate-enum-value", at(path, i))
        else
        end
        members[value] = true
        table.insert(normalized, value)
      end
      node = {kind = "enum", members = members, form = normalized}
    elseif (tag == "fn") then
      if (form_count ~= 3) then
        bad_definition("invalid-form", path)
      else
      end
      local signature = {kind = "fn", args = {}, returns = {}, form = {"fn"}}
      for i, phase in ipairs({"args", "returns"}) do
        local position = (i + 1)
        local block = rawget(form, position)
        local block_path = at(path, position)
        local size = dense_length(block, context, block_path)
        if (rawget(block, 1) ~= phase) then
          bad_definition("invalid-signature", block_path)
        else
        end
        if ((size - 1) > arity_limit) then
          raise("schema-definition-limit", "max-arity", block_path)
        else
        end
        local normalized = {phase}
        for j = 2, size do
          local child = compile_node(rawget(block, j), context, (depth + 1), at(block_path, j))
          table.insert(signature[phase], child)
          table.insert(normalized, child.form)
        end
        table.insert(signature.form, normalized)
      end
      node = signature
    elseif (tag == "ref") then
      if (form_count ~= 2) then
        bad_definition("invalid-form", path)
      else
      end
      local name = rawget(form, 2)
      check_name(name, at(path, 2))
      local reference = {kind = "ref", name = name, form = {"ref", name}}
      table.insert(context.references, {node = reference, path = copy(path)})
      node = reference
    elseif (tag == "sequence") then
      if (form_count ~= 2) then
        bad_definition("invalid-form", path)
      else
      end
      local child = compile_node(rawget(form, 2), context, (depth + 1), at(path, 2))
      node = {kind = "sequence", element = child, form = {"sequence", child.form}}
    elseif (tag == "record") then
      if (form_count < 2) then
        bad_definition("invalid-form", path)
      else
      end
      local options = rawget(form, 2)
      check_options(options, {closed = true}, context, at(path, 2))
      local closed = rawget(options, "closed")
      if ((closed ~= nil) and (type(closed) ~= "boolean")) then
        bad_definition("expected-boolean", at(at(path, 2), "closed"))
      else
      end
      local fields = {}
      local known = {}
      local normalized = {"record", {closed = (closed == true)}}
      for i = 3, form_count do
        step(context, path)
        local field = rawget(form, i)
        local field_path = at(path, i)
        local size = dense_length(field, context, field_path)
        if ((size ~= 2) and (size ~= 3)) then
          bad_definition("invalid-field", field_path)
        else
        end
        local key = rawget(field, 1)
        if (type(key) ~= "string") then
          bad_definition("expected-field-name", at(field_path, 1))
        else
        end
        if (#key > token_limit) then
          raise("schema-definition-limit", "max-token-bytes", at(field_path, 1))
        else
        end
        if rawget(known, key) then
          bad_definition("duplicate-field", at(field_path, 1))
        else
        end
        local field_options
        if (size == 3) then
          field_options = rawget(field, 2)
        else
          field_options = {}
        end
        check_options(field_options, {optional = true}, context, at(field_path, 2))
        local optional = rawget(field_options, "optional")
        if ((optional ~= nil) and (type(optional) ~= "boolean")) then
          bad_definition("expected-boolean", at(field_path, 2))
        else
        end
        local child = compile_node(rawget(field, size), context, (depth + 1), at(field_path, size))
        table.insert(fields, {key = key, optional = (optional == true), node = child})
        known[key] = true
        local function _47_()
          if optional then
            return {key, {optional = true}, child.form}
          else
            return {key, child.form}
          end
        end
        table.insert(normalized, _47_())
      end
      node = {kind = "record", closed = (closed == true), fields = fields, known = known, form = normalized}
    else
      node = bad_definition("unknown-schema", path)
    end
    context.active[form] = nil
    return node
  end
end
local function lookup(schema)
  local entry = ((type(schema) == "table") and rawget(handles, schema))
  if not entry then
    raise("schema-usage", "expected-schema-handle", {})
  else
  end
  return entry
end
local function add_problem(context, path, code, expected, omitted, boundary)
  local problem = {path = copy(path), code = code, expected = expected}
  if omitted then
    problem["key-omitted"] = true
  else
  end
  if (boundary ~= nil) then
    problem["limit"] = boundary
  else
  end
  table.insert(context.problems, problem)
  if (#context.problems >= context["problem-limit"]) then
    context["stopped"] = true
    return nil
  else
    return nil
  end
end
local function byte_before_3f(left, right)
  local position = 1
  local difference = 0
  local common = math.min(#left, #right)
  while ((difference == 0) and (position <= common)) do
    difference = (string.byte(left, position) - string.byte(right, position))
    position = (position + 1)
  end
  if (difference == 0) then
    return (#left < #right)
  else
    return (difference < 0)
  end
end
local function definition_context(limits)
  return {limits = limits, work = 0, active = {}, references = {}, ["limit-kind"] = "schema-definition-limit"}
end
local function link_references(context, definitions)
  for _, reference in ipairs(context.references) do
    step(context, reference.path)
    local target = rawget(definitions, reference.node.name)
    if (target == nil) then
      bad_definition("unknown-reference", reference.path)
    else
    end
    reference.node["target"] = target
  end
  local targets = {}
  for _, reference in ipairs(context.references) do
    local seen = {}
    local target = reference.node
    local hops = 0
    while (target.kind == "ref") do
      step(context, reference.path)
      if rawget(seen, target) then
        bad_definition("unguarded-reference-cycle", reference.path)
      else
      end
      seen[target] = true
      hops = (hops + 1)
      check_depth(context, hops, reference.path)
      target = target.target
    end
    table.insert(targets, target)
  end
  for i, reference in ipairs(context.references) do
    reference.node["target"] = targets[i]
  end
  return nil
end
local function check_graph(node, context, depth, path, seen)
  step(context, path)
  if not rawget(seen, node) then
    check_depth(context, depth, path)
    seen[node] = true
    if (node.kind == "ref") then
      return check_graph(node.target, context, (depth + 1), path, seen)
    elseif (node.kind == "sequence") then
      return check_graph(node.element, context, (depth + 1), at(path, 2), seen)
    elseif (node.kind == "record") then
      for i, field in ipairs(node.fields) do
        check_graph(field.node, context, (depth + 1), at(path, (i + 2)), seen)
      end
      return nil
    elseif (node.kind == "fn") then
      for _, phase in ipairs({"args", "returns"}) do
        for i, child in ipairs(node[phase]) do
          check_graph(child, context, (depth + 1), at(at(path, phase), i), seen)
        end
      end
      return nil
    else
      return nil
    end
  else
    return nil
  end
end
local function registry(definitions)
  if (type(definitions) ~= "table") then
    bad_definition("expected-definitions", {})
  else
  end
  local context = definition_context(read_limits(nil))
  context["building-registry"] = true
  local names = {}
  for name, _ in next, definitions do
    step(context, {})
    check_name(name, {})
    table.insert(names, name)
  end
  table.sort(names, byte_before_3f)
  local nodes = {}
  for _, name in ipairs(names) do
    nodes[name] = compile_node(rawget(definitions, name), context, 1, {name})
  end
  link_references(context, nodes)
  local seen = {}
  for _, name in ipairs(names) do
    check_graph(nodes[name], context, 1, {name}, seen)
  end
  local handle = setmetatable({}, {__metatable = "finocchio.schema.registry"})
  registries[handle] = nodes
  return handle
end
local function compile_schema(form, options)
  local limits = read_limits(options)
  local context = definition_context(limits)
  local supplied = (options and rawget(options, "registry"))
  if (supplied ~= nil) then
    if not ((type(supplied) == "table") and rawget(registries, supplied)) then
      bad_definition("expected-registry", {"registry"})
    else
    end
    context["registry"] = supplied
  else
  end
  local node = compile_node(form, context, 1, {})
  local definitions
  if context.registry then
    definitions = registries[context.registry]
  else
    definitions = {}
  end
  link_references(context, definitions)
  check_graph(node, context, 1, {}, {})
  local handle = setmetatable({}, {__metatable = "finocchio.schema"})
  handles[handle] = {node = node, limits = limits, registry = ((#context.references > 0) and context.registry)}
  return handle
end
local function sequence_size(value, context, path)
  local count = 0
  local invalid_key = false
  for key, _ in next, value do
    step(context, path)
    if (integer_3f(key) and (key > 0)) then
      count = (count + 1)
    else
      invalid_key = true
    end
  end
  if invalid_key then
    add_problem(context, path, "invalid-sequence-key", "positive-integer-key", true)
    return nil
  else
    local i = 1
    while ((i <= count) and (rawget(value, i) ~= nil)) do
      step(context, path)
      i = (i + 1)
    end
    if (i <= count) then
      add_problem(context, at(path, i), "sequence-hole", "present-element", false)
      return nil
    else
      return count
    end
  end
end
local function check_node(node, value, context, depth, path)
  if not context.stopped then
    step(context, path)
    check_depth(context, depth, path)
    local kind = node.kind
    local structural = ((kind == "record") or (kind == "sequence"))
    local valid_type
    if (kind == "integer") then
      valid_type = integer_3f(value)
    elseif ((kind == "enum") or (kind == "ref")) then
      valid_type = true
    elseif (kind == "fn") then
      valid_type = (type(value) == "function")
    elseif structural then
      valid_type = (type(value) == "table")
    else
      valid_type = (type(value) == kind)
    end
    local cyclic = (structural and valid_type and rawget(context.active, value))
    if (structural and valid_type and not cyclic) then
      context.active[value] = true
    else
    end
    if (kind == "ref") then
      check_node(node.target, value, context, depth, path)
    elseif not valid_type then
      local expected
      if (kind == "fn") then
        expected = "function"
      else
        expected = kind
      end
      add_problem(context, path, ("expected-" .. expected), expected, false)
    elseif cyclic then
      add_problem(context, path, "cyclic-value", "acyclic-value", false)
    elseif (kind == "enum") then
      if not rawget(node.members, value) then
        add_problem(context, path, "not-in-enum", "enum", false)
      else
      end
    elseif (kind == "sequence") then
      local count = sequence_size(value, context, path)
      if count then
        local i = 1
        while ((i <= count) and not context.stopped) do
          check_node(node.element, rawget(value, i), context, (depth + 1), at(path, i))
          i = (i + 1)
        end
      else
      end
    elseif (kind == "record") then
      local i = 1
      while ((i <= #node.fields) and not context.stopped) do
        local field = node.fields[i]
        local child = rawget(value, field.key)
        local child_path = at(path, field.key)
        step(context, child_path)
        if (child == nil) then
          if not field.optional then
            add_problem(context, child_path, "missing-field", field.node.kind, false)
          else
          end
        else
          check_node(field.node, child, context, (depth + 1), child_path)
        end
        i = (i + 1)
      end
      if not context.stopped then
        local unknown = nil
        local invalid_key = false
        local oversized_key = false
        for key, _ in next, value do
          step(context, path)
          if (type(key) ~= "string") then
            invalid_key = true
          else
            if (node.closed and not rawget(node.known, key)) then
              if (#key > token_limit) then
                oversized_key = true
              else
                if (unknown == nil) then
                  unknown = {}
                else
                end
                table.insert(unknown, key)
              end
            else
            end
          end
        end
        if unknown then
          table.sort(unknown, byte_before_3f)
          local j = 1
          while ((j <= #unknown) and not context.stopped) do
            add_problem(context, at(path, unknown[j]), "unknown-field", "declared-field", false)
            j = (j + 1)
          end
        else
        end
        if (oversized_key and not context.stopped) then
          add_problem(context, path, "unknown-field", "declared-field", true)
        else
        end
        if (invalid_key and not context.stopped) then
          add_problem(context, path, "invalid-key-type", "string-key", true)
        else
        end
      else
      end
    else
      if node.options then
        local minimum = rawget(node.options, "min")
        local maximum = rawget(node.options, "max")
        local min_length = rawget(node.options, "min-length")
        if (min_length and (#value < min_length)) then
          add_problem(context, path, "too-short", "min-length", false, min_length)
        elseif (minimum and (value < minimum)) then
          add_problem(context, path, "below-minimum", "min", false, minimum)
        elseif (maximum and (value > maximum)) then
          add_problem(context, path, "above-maximum", "max", false, maximum)
        else
        end
      else
      end
    end
    if (structural and valid_type and not cyclic) then
      context.active[value] = nil
      return nil
    else
      return nil
    end
  else
    return nil
  end
end
local function inspect(schema, value, first_only)
  local entry = lookup(schema)
  local context
  local _86_
  if first_only then
    _86_ = 1
  else
    _86_ = entry.limits["max-problems"]
  end
  context = {limits = entry.limits, work = 0, problems = {}, active = {}, ["limit-kind"] = "schema-validation-limit", ["problem-limit"] = _86_, stopped = false}
  check_node(entry.node, value, context, 1, {})
  if (#context.problems > 0) then
    return {kind = "schema-validation", problems = context.problems, truncated = context.stopped}
  else
    return nil
  end
end
local function validate(schema, value)
  return (inspect(schema, value, true) == nil)
end
local function explain(schema, value)
  return inspect(schema, value, false)
end
local function assert_value(schema, value)
  local report = explain(schema, value)
  if report then
    local function _89_(_)
      return "schema-validation: invalid value"
    end
    error(setmetatable(report, {__tostring = _89_}), 0)
  else
  end
  return value
end
local function schema_form(schema)
  return copy(lookup(schema).node.form)
end
local function resolved(node)
  if (node.kind == "ref") then
    return node.target
  else
    return node
  end
end
local function contract_error(code, blame, role, phase, path, extra)
  local report = {kind = "schema-contract", code = code, blame = blame, role = role, phase = phase, path = copy(path)}
  for key, value in next, extra do
    report[key] = value
  end
  local function _92_(e)
    return ("schema-contract: " .. e.code .. " (" .. e.blame .. ")")
  end
  return error(setmetatable(report, {__tostring = _92_}), 0)
end
local function read_parties(parties)
  if (type(parties) ~= "table") then
    raise("schema-usage", "expected-parties", {})
  else
  end
  for key, _ in next, parties do
    if ((key ~= "provider") and (key ~= "caller")) then
      raise("schema-usage", "unknown-party-option", {})
    else
    end
  end
  for _, key in ipairs({"provider", "caller"}) do
    local value = rawget(parties, key)
    if not ((type(value) == "string") and (#value > 0) and (#value <= token_limit)) then
      raise("schema-usage", "invalid-party-label", {key})
    else
    end
  end
  return rawget(parties, "provider"), rawget(parties, "caller")
end
local function check_contract(node, context, depth, path, inside_data, seen)
  step(context, path)
  check_depth(context, depth, path)
  local actual = resolved(node)
  if (inside_data and (actual.kind == "fn")) then
    raise("schema-usage", "embedded-function-contract", path)
  else
  end
  local visited
  if inside_data then
    visited = seen.data
  else
    visited = seen.boundaries
  end
  if not rawget(visited, actual) then
    visited[actual] = true
    if (actual.kind == "fn") then
      for _, phase in ipairs({"args", "returns"}) do
        for i, child in ipairs(actual[phase]) do
          check_contract(child, context, (depth + 1), at(at(path, phase), i), false, seen)
        end
      end
      return nil
    elseif (actual.kind == "record") then
      for _, field in ipairs(actual.fields) do
        check_contract(field.node, context, (depth + 1), at(path, field.key), true, seen)
      end
      return nil
    elseif (actual.kind == "sequence") then
      return check_contract(actual.element, context, (depth + 1), at(path, 1), true, seen)
    else
      return nil
    end
  else
    return nil
  end
end
local unpack_values = (table.unpack or _G.unpack)
local function wrap_node(signature, implementation, limits, provider, caller, path, depth)
  if (depth > limits["max-depth"]) then
    raise("schema-contract-limit", "max-depth", path)
  else
  end
  local function boundary(phase, ...)
    local schemas = signature[phase]
    local count = select("#", ...)
    local boundary_path = at(path, phase)
    local role
    if (phase == "args") then
      role = "caller"
    else
      role = "provider"
    end
    local blame
    if (phase == "args") then
      blame = caller
    else
      blame = provider
    end
    if (count ~= #schemas) then
      contract_error("arity-mismatch", blame, role, phase, boundary_path, {expected = #schemas, actual = count})
    else
    end
    local items = {...}
    local context = {limits = limits, work = 0, problems = {}, active = {}, ["limit-kind"] = "schema-contract-limit", ["problem-limit"] = limits["max-problems"], stopped = false}
    local i = 1
    while ((i <= count) and not context.stopped) do
      check_node(schemas[i], rawget(items, i), context, 1, at(boundary_path, i))
      i = (i + 1)
    end
    if (#context.problems > 0) then
      contract_error("invalid-value", blame, role, phase, boundary_path, {problems = context.problems, truncated = context.stopped})
    else
    end
    for j = 1, count do
      local child = resolved(schemas[j])
      if (child.kind == "fn") then
        step(context, boundary_path)
        local _105_
        if (phase == "args") then
          _105_ = caller
        else
          _105_ = provider
        end
        local _107_
        if (phase == "args") then
          _107_ = provider
        else
          _107_ = caller
        end
        items[j] = wrap_node(child, rawget(items, j), limits, _105_, _107_, at(boundary_path, j), (depth + 1))
      else
      end
    end
    return unpack_values(items, 1, count)
  end
  local function finish(...)
    return boundary("returns", ...)
  end
  local function _110_(...)
    return finish(implementation(boundary("args", ...)))
  end
  return _110_
end
local function wrap(schema, implementation, parties)
  local entry = lookup(schema)
  local signature = resolved(entry.node)
  if (signature.kind ~= "fn") then
    raise("schema-usage", "expected-function-schema", {})
  else
  end
  local provider, caller = read_parties(parties)
  local context = {limits = entry.limits, work = 0, ["limit-kind"] = "schema-contract-limit"}
  check_contract(signature, context, 1, {}, false, {data = {}, boundaries = {}})
  if (type(implementation) ~= "function") then
    contract_error("expected-function", provider, "provider", "wrap", {}, {})
  else
  end
  return wrap_node(signature, implementation, entry.limits, provider, caller, {}, 1)
end
return {schema = {compile = compile_schema, registry = registry, validate = validate, explain = explain, assert = assert_value, form = schema_form}, contract = {wrap = wrap}}