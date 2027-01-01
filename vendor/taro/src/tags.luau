--!strict
-- What `taro check` adds to the generated code of `case` and `match`: calls of a Luau type
-- function, which compares the tags in the patterns with the type of the value. They exist only
-- for the type checker, and only with the compiler's `check` option.
local Reader = require("./reader")
type Node = Reader.Node
type Set = {[string]: boolean}

local functionName = "__taro_case"

-- `__taro_case<typeof(value), Tags, Clauses, Position>` fails when a tag in a pattern is no
-- value of the type, or a tag of the type has no clause. The error has a line for each mistake,
-- a position and a message. A position is "line:column" in the Taro file, padded with spaces
-- so that the lines sort by it. The last argument is that of the case.
--
-- Tags has a field for each tag in the patterns, named by its position. Its type has the shape
-- of the pattern, reduced to the tag, written as {"tag"}, and the literal fields beside it.
--
-- Clauses has a field for each clause, or none when nothing is to be reported as missing. In
-- a pattern, `unknown` matches anything, `string` stands for a name, `number` for a pattern
-- that may not match, and a field "(guard)" for a clause with a guard.
local source = [[
type function __taro_case(value: type, uses: type, clauses: type, position: type): type
	local reports: {string} = {}
	-- The members of a union, also of the unions in it.
	local function parts(t: type?): {type}
		if not t then return {} end
		if not t:is("union") then return { t } end
		local found: {type} = {}
		for _, member in t:components() do
			for _, part in parts(member) do
				table.insert(found, part)
			end
		end
		return found
	end
	-- The values of a type made of literals; none for any other type.
	local function literals(t: type?): {[any]: boolean}
		local found: {[any]: boolean} = {}
		for _, item in parts(t) do
			if not item:is("singleton") then return {} end
			found[item:value()] = true
		end
		return found
	end
	-- A tag as Taro writes it.
	local function name(tag: any): string
		if type(tag) ~= "string" then return tostring(tag) end
		local text: string = tag
		if text:find('^[^%s%c"()%[%]{};]+$') then return ":" .. text end
		return '"' .. text:gsub('[\\"]', "\\%0"):gsub("\n", "\\n"):gsub("%c", "?") .. '"'
	end

	local function checkTag(at: any, pattern: type)
		local names: {string}, listed: {[any]: boolean} = {}, {}
		local tag: any = nil
		local unsure = false
		-- `live` is false for a type that a literal field beside the tag rules out.
		local function visit(t: type, path: type, live: boolean)
			local item = if path:indexer() then path:readindexer() else nil
			if t:is("union") then
				for _, member in parts(t) do
					visit(member, path, live)
				end
			elseif item then
				tag = item.result:value()
				if t:is("singleton") then
					local other: any = t:value()
					unsure = unsure or other == tag
					if live and not listed[other] then
						listed[other] = true
						table.insert(names, (name(other)))
					end
				elseif not (t:is("nil") or t:is("never") or t:is("table") or t:is("function")) then
					unsure = true
				end
			elseif t:is("table") then
				for key, field in path:properties() do
					local wanted, given = literals(field.read), literals(t:readproperty(key))
					local common = next(wanted) == nil or next(given) == nil
					for literal in wanted do
						common = common or given[literal] == true
					end
					live = live and common
				end
				for key, field in path:properties() do
					local below = field.read
					local beside = literals(below)
					if below and next(beside) == nil then
						local inner = t:readproperty(key)
						if inner then
							visit(inner, below, live)
						elseif live then
							unsure = true
						end
					end
				end
			elseif not (t:is("nil") or t:is("never") or t:is("singleton") or t:is("string") or t:is("number")
				or t:is("boolean") or t:is("function")) then
				unsure = true
			end
		end
		visit(value, pattern, true)
		if not unsure and #names > 0 then
			table.sort(names)
			table.insert(reports, at .. " no value here is " .. name(tag) .. "; the type has " .. table.concat(names, " "))
		end
	end

	local function checkClauses()
		local guard = types.singleton("(guard)")
		local patterns: {type} = {}
		for _, clause in clauses:properties() do
			for _, part in parts(clause.read) do
				table.insert(patterns, part)
			end
		end
		local tables: {type}, tags: {any} = {}, {}
		for _, item in parts(value) do
			if item:is("singleton") then
				table.insert(tags, (item:value()))
			elseif item:is("table") then
				table.insert(tables, item)
			elseif not item:is("nil") then
				return
			end
		end
		if #patterns == 0 or #tags + #tables < 2 then return end
		-- The field whose literals tell the tables apart, if possible one that a pattern tests.
		local field: type? = nil
		local tested = false
		if #tables > 0 then
			for key in tables[1]:properties() do
				local seen: {[any]: boolean} = {}
				local apart = true
				for _, item in tables do
					local values = literals(item:readproperty(key))
					apart = apart and next(values) ~= nil
					for tag in values do
						apart = apart and not seen[tag]
						seen[tag] = true
					end
				end
				local named = false
				for _, pattern in patterns do
					if pattern:is("table") then
						local inner = pattern:readproperty(guard)
						local source = if inner and inner:is("table") then inner else pattern
						local values = literals(source:readproperty(key))
						named = named or next(values) ~= nil
					end
				end
				if apart and (not field or (named and not tested)
					or (named == tested and tostring(key:value()) < tostring(field:value()))) then
					field, tested = key, named
				end
			end
			if not field then return end
		end
		-- Whether a pattern matches every value of a type. `fixed` gives values of its fields.
		local function covers(t: type?, pattern: type, fixed: {[any]: any}): boolean
			if pattern:is("unknown") or pattern:is("string") then
				return t ~= nil or pattern:is("unknown")
			elseif t and t:is("union") then
				for _, item in parts(t) do
					if not covers(item, pattern, {}) then return false end
				end
				return true
			elseif pattern:is("union") then
				for _, item in parts(pattern) do
					if covers(t, item, fixed) then return true end
				end
				return false
			elseif pattern:is("singleton") then
				return t ~= nil and t:is("singleton") and t:value() == pattern:value()
			elseif not pattern:is("table") or not t or pattern:readproperty(guard) then
				return false
			elseif t:is("table") then
				for key, inner in pattern:properties() do
					local value = fixed[key:value()]
					local given = if value ~= nil then types.singleton(value) else t:readproperty(key)
					if not inner.read or not covers(given, inner.read, {}) then return false end
				end
				return true
			end
			return t:is("nil") or t:is("any") or t:is("unknown") or t:is("generic") or t:is("intersection")
		end
		-- Whether the patterns together match every value of a type: one of them does, or they do
		-- for each value of another field that a pattern compares with a literal.
		local function covered(t: type, fixed: {[any]: any}): boolean
			for _, pattern in patterns do
				if covers(t, pattern, fixed) then return true end
			end
			for _, pattern in patterns do
				if not (t:is("table") and pattern:is("table")) then continue end
				for key, inner in pattern:properties() do
					local wanted, given = literals(inner.read), literals(t:readproperty(key))
					if next(wanted) ~= nil and next(given) ~= nil and fixed[key:value()] == nil then
						for literal in given do
							local more = table.clone(fixed)
							more[key:value()] = literal
							if not covered(t, more) then return false end
						end
						return true
					end
				end
			end
			return false
		end
		local missing: {string} = {}
		for _, tag in tags do
			if not covered(types.singleton(tag), {}) then
				table.insert(missing, (name(tag)))
			end
		end
		for _, item in tables do
			local key = field :: type
			for tag in literals(item:readproperty(key)) do
				if not covered(item, { [key:value()] = tag }) then
					local text: string = name(tag)
					table.insert(missing, "{:" .. tostring(key:value()) .. " " .. text .. "}")
				end
			end
		end
		if #missing > 0 then
			table.sort(missing)
			local at: any = position:value()
			table.insert(reports, at .. " case does not handle " .. table.concat(missing, ", "))
		end
	end

	for key, use in uses:properties() do
		if use.read then checkTag(key:value(), use.read) end
	end
	checkClauses()
	if #reports > 0 then
		table.sort(reports)
		error("\n" .. table.concat(reports, "\n"), 0)
	end
	return value
end
]]

-- `__taro_loop<typeof(value), Report>` fails with the report, a position and a message, when the
-- value of a loop with one binding is an array, whose loop gives the index first.
local loopName = "__taro_loop"
local loopSource = [[
type function __taro_loop(value: type, report: type): type
	local arrays, others = 0, 0
	local function visit(t: type)
		if t:is("union") then
			for _, member in t:components() do
				visit(member)
			end
		elseif not t:is("nil") then
			local index = if t:is("table") and not t:metatable() then t:indexer() else nil
			if index and index.index:is("number") then arrays += 1 else others += 1 end
		end
	end
	visit(value)
	if arrays > 0 and others == 0 then
		error("\n" .. report:value() :: any, 0)
	end
	return value
end
]]

-- `__taro_note<Report>` fails with the report.
local noteName = "__taro_note"
local noteSource = [[
type function __taro_note(report: type): type
	error("\n" .. report:value() :: any, 0)
	return report
end
]]

-- The declarations that code using the type functions needs.
local function declarations(code: string): string
	return (if code:find(functionName .. "<", 1, true) then source else "")
		.. (if code:find(loopName .. "<", 1, true) then loopSource else "")
		.. (if code:find(noteName .. "<", 1, true) then noteSource else "")
end

local function isForm(node: Node?, ...: string): boolean
	local head = if node and node.kind == "list" then node.items[1] else nil
	return head ~= nil and head.kind == "symbol" and table.find({ ... }, head.value) ~= nil
end

-- A literal that can be a tag, as a Luau type: a keyword, a string, true or false.
local function tagType(node: Node): string?
	local text = if node.kind == "string" then node.value
		elseif node.kind == "symbol" then node.value:match("^:(.+)$")
		else nil
	if text then
		return '"' .. text:gsub('[%c"\\\128-\255]', function(byte)
			return ("\\%03d"):format(byte:byte())
		end) .. '"'
	end
	return if node.kind == "symbol" and (node.value == "true" or node.value == "false") then node.value else nil
end

-- A tag, or an `or` of tags, as a type.
local function literalType(node: Node): string?
	if not isForm(node, "or") then
		return tagType(node)
	end
	local parts: {string} = {}
	for i = 2, #node.items do
		local part = literalType(node.items[i])
		if not part then
			return nil
		end
		table.insert(parts, part)
	end
	return if #parts > 0 then "(" .. table.concat(parts, " | ") .. ")" else nil
end

-- The entries of a map pattern whose keys are names, `key` being the name as a string literal.
local function entries(pattern: Node): ({{key: string, value: Node}}, boolean)
	local found: {{key: string, value: Node}}, seen: Set = {}, {}
	local all = true
	for i = 1, #pattern.items - 1, 2 do
		local at, value = pattern.items[i], pattern.items[i + 1]
		local key = tagType(at)
		if at.kind == "symbol" and at.value == ":" then
			key = '"' .. value.value:gsub("^%?", "") .. '"'
		end
		if key and key:sub(1, 1) == '"' and not seen[key] then
			seen[key] = true
			table.insert(found, { key = key, value = value })
		elseif not (at.kind == "symbol" and at.value == "&as" and value.kind == "symbol") then
			all = false
		end
	end
	return found, all
end

type Tag = { node: Node, type: string }
-- Each tag in a pattern, with the type that shows where it is.
local function tagsIn(pattern: Node): {Tag}
	local found: {Tag} = {}
	local own = tagType(pattern)
	if own then
		table.insert(found, { node = pattern, type = "{" .. own .. "}" })
	elseif isForm(pattern, "or") then
		for i = 2, #pattern.items do
			for _, tag in tagsIn(pattern.items[i]) do
				table.insert(found, tag)
			end
		end
	elseif pattern.kind == "map" then
		local fields = entries(pattern)
		for i, entry in fields do
			local beside = ""
			for j, other in fields do
				local literal = if i ~= j then literalType(other.value) else nil
				beside ..= if literal then ", [" .. other.key .. "]: " .. literal else ""
			end
			for _, tag in tagsIn(entry.value) do
				table.insert(found, { node = tag.node, type = "{[" .. entry.key .. "]: " .. tag.type .. beside .. "}" })
			end
		end
	end
	return found
end

-- A pattern as a type in Clauses. `pinned` tells whether a name compares with a local.
local function patternType(pattern: Node, pinned: (string) -> boolean, bound: Set): string
	local literal = tagType(pattern)
	if literal then
		return literal
	elseif pattern.kind == "symbol" and pattern.value ~= "nil" and pattern.value:sub(1, 1) ~= ":" then
		local name = pattern.value
		if name == "_" or name:sub(1, 1) == "?" then
			return "unknown"
		elseif bound[name] or pinned(name) then
			return "number"
		end
		bound[name] = true
		return "string"
	elseif isForm(pattern, "or") then
		local parts: {string} = {}
		for i = 2, #pattern.items do
			table.insert(parts, patternType(pattern.items[i], pinned, table.clone(bound)))
		end
		return "(" .. table.concat(parts, " | ") .. ")"
	elseif pattern.kind == "map" then
		local fields, all = entries(pattern)
		local parts: {string} = if all then {} else { '["(guard)"]: number' }
		for _, entry in fields do
			table.insert(parts, "[" .. entry.key .. "]: " .. patternType(entry.value, pinned, bound))
		end
		return "{" .. table.concat(parts, ", ") .. "}"
	end
	return "number"
end

export type Clause = { pattern: Node, guarded: boolean }
-- The clauses of a case as the type Clauses, or nil when a clause catches every value or none
-- has a tag.
local function clausesType(clauses: {Clause}, pinned: (string) -> boolean): string?
	local parts: {string} = {}
	local tagged = false
	local function add(pattern: Node, guarded: boolean): boolean
		if isForm(pattern, "or") then
			for i = 2, #pattern.items do
				if not add(pattern.items[i], guarded) then
					return false
				end
			end
			return true
		end
		tagged = tagged or #tagsIn(pattern) > 0
		local text = patternType(pattern, pinned, {})
		if text == "unknown" or text == "string" then
			return guarded
		elseif text ~= "number" then
			table.insert(parts, "a" .. #parts + 1 .. ": " .. (if guarded then '{["(guard)"]: ' .. text .. "}" else text))
		end
		return true
	end
	for _, clause in clauses do
		if not add(clause.pattern, clause.guarded) then
			return nil
		end
	end
	return if tagged and #parts > 0 then "{" .. table.concat(parts, ", ") .. "}" else nil
end

-- Whether a form has no value of its own, so that a case of such forms is run for its effects.
local function effect(node: Node): boolean
	if isForm(node, "do", "let", "when") then
		return effect(node.items[#node.items])
	end
	return isForm(node, "set", "tset", "each", "for", "while", "break", "continue", "comment")
end

export type Scan = {
	-- The cases whose value may be nil on purpose: the operand of `or`, a condition, the body
	-- of icollect, or the result of a function literal passed to a call.
	optional: {[Node]: boolean},
	-- The vars that `set` gives a value whose type may be narrower than the type of the var.
	narrowed: Set,
}
local function scan(nodes: {Node}): Scan
	local optional: {[Node]: boolean}, narrowed: Set = {}, {}
	local function result(node: Node)
		local items = node.items
		if isForm(node, "case", "match") then
			optional[node] = true
			for i = 4, #items, 2 do
				result(items[i])
			end
		elseif isForm(node, "if") then
			for i = 3, #items do
				if i % 2 == 1 or i == #items then
					result(items[i])
				end
			end
		elseif isForm(node, "do", "let", "when") then
			result(items[#items])
		elseif isForm(node, "or") then
			result(items[#items])
		end
	end
	local function visit(node: Node)
		local items = node.items
		local head = if node.kind == "list" then items[1] else nil
		local op = if head and head.kind == "symbol" then head.value else nil
		if op == "if" then
			for i = 2, #items - 1, 2 do
				result(items[i])
			end
		elseif op == "when" or op == "while" or op == "case" or op == "match" then
			if items[2] then
				result(items[2])
			end
		elseif op == "or" or op == "and" or op == "not" or op == "=" or op == "~=" or op == "not=" then
			for i = 2, if op == "or" then #items - 1 else #items do
				result(items[i])
			end
		elseif op == "icollect" or op == "collect" or op == "fcollect" or op == "-?>" or op == "-?>>" or op == "?." then
			for i = if op:find("^%-") or op == "?." then 2 else 3, #items do
				result(items[i])
			end
		elseif op == "set" and items[3] then
			local value = items[3]
			-- A number has no narrower type, and a call gives the type its function declares.
			local wide = value.kind == "number" or (value.kind == "list" and not isForm(value,
				"if", "or", "and", "do", "let", "when", "case", "match", ".", "?.", "values", "->", "->>", "-?>", "-?>>",
				"doto", "icollect", "collect", "fcollect", "accumulate", "faccumulate", "pick-values", "::", ":"))
			local targets = if items[2].kind == "symbol" then { items[2] } else items[2].items
			for _, target in if wide then {} else targets do
				narrowed[target.value] = true
			end
		elseif head and not isForm(node, "local", "var", "do", "let", "fn") then
			for i = 2, #items do
				local item = items[i]
				local at = 2
				if isForm(item, "fn") then
					while item.items[at] and item.items[at].kind ~= "vector" do
						at += 1
					end
					local arrow = item.items[at + 1]
					if arrow and not (arrow.kind == "symbol" and arrow.value == "->") then
						result(item.items[#item.items])
					end
				end
			end
		end
		for _, item in items do
			visit(item)
		end
	end
	for _, node in nodes do
		visit(node)
	end
	return { optional = optional, narrowed = narrowed }
end

-- The names with a field that `node` compares with a value, as `s` in (= s.kind :a). The type
-- of the field stays narrowed after a call that changes it, so it is no ground for a report.
-- Leaves out the functions in `node`.
local function compared(node: Node, found: {Node})
	if isForm(node, "=", "~=", "not=") then
		for i = 2, #node.items do
			local operand = node.items[i]
			local base = if isForm(operand, ".") then operand.items[2] else operand
			if base and base.kind == "symbol" and base.value:sub(1, 1) ~= ":"
				and (base ~= operand or base.value:find(".", 1, true)) then
				table.insert(found, base)
			end
		end
	end
	for _, item in node.items do
		if not isForm(item, "fn") then
			compared(item, found)
		end
	end
end

-- The names of Luau's built-in types that a parameter is hardly ever named as.
local typeNames: Set = { number = true, string = true, boolean = true, any = true, unknown = true, never = true }

-- Whether `node` reads the name `name`, also for a field or a method of it. A call such as
-- (string.upper x) that passes the parameter `before` is most likely meant for Luau's library, so
-- that is no use of a parameter named `string`.
local function mentions(node: Node, name: string, before: string): boolean
	if node.kind == "symbol" then
		return node.value:match("^[^.:]+") == name
	end
	local head = if node.kind == "list" then node.items[1] else nil
	local field = if head and head.kind == "symbol" then head.value:match("^string%.([%w_]+)$") else nil
	local library = field ~= nil and name == "string" and (string :: any)[field] ~= nil
	if library then
		library = false
		for i = 2, #node.items do
			library = library or mentions(node.items[i], before, name)
		end
	end
	for i, item in node.items do
		if not (library and i == 1) and mentions(item, name, before) then
			return true
		end
	end
	return false
end

-- The parameters in `vector` that are only the name of a type and follow the name of a parameter, as in
-- [x number], in a function whose `forms` do not use them. Each comes with the parameter before it.
local function misplacedTypes(vector: Node, forms: {Node}): {{name: Node, parameter: Node}}
	local found: {{name: Node, parameter: Node}} = {}
	for i = 2, #vector.items do
		local item, before = vector.items[i], vector.items[i - 1]
		if item.kind ~= "symbol" or not typeNames[item.value] or item.quoted or before.kind ~= "symbol"
			or before.value:find(":", 1, true) or typeNames[before.value]
			or (i > 2 and vector.items[i - 2].value:sub(-1) == ":") then
			continue
		end
		local used = false
		for _, form in forms do
			used = used or mentions(form, item.value, before.value)
		end
		if not used then
			table.insert(found, { name = item, parameter = before })
		end
	end
	return found
end

-- Whether a line of generated code is a report that taro.luau writes with the `check` option.
local function isCheck(line: string?): boolean
	return line ~= nil and line:find("^%s*type __taro_check%d+ = ") ~= nil
end

return {
	functionName = functionName, loopName = loopName, noteName = noteName, misplacedTypes = misplacedTypes, isCheck = isCheck, declarations = declarations, tagsIn = tagsIn, clausesType = clausesType,
	effect = effect, scan = scan, compared = compared,
}
