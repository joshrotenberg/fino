--!strict
-- The declared types of functions, read from their source, so that the compiler can write the
-- types of a function literal's parameters at a call: Luau does not infer them when the
-- function called is generic.
local Reader = require("./reader")
type Node = Reader.Node

export type Parameter = { type: Node?, rest: boolean }
export type Signature = { generics: {[string]: boolean}, parameters: {Parameter}, result: Node? }

local function token(node: Node?, value: string): boolean
	return node ~= nil and node.kind == "symbol" and node.value == value
end

-- The parameters of a vector such as [f: (-> [T] U) xs: [T]].
local function parameters(vector: Node): {Parameter}
	local found: {Parameter} = {}
	local items, i = vector.items, 1
	while i <= #items do
		local item = items[i]
		local rest = item.kind == "symbol" and item.value:match("^%.%.%.:?$") ~= nil
		if item.kind == "symbol" and item.value:sub(-1) == ":" and #item.value > 1 then
			table.insert(found, { type = items[i + 1], rest = rest })
			i += 2
		elseif item.kind ~= "symbol" and token(items[i + 1], ":") then
			table.insert(found, { type = items[i + 2], rest = false })
			i += 3
		else
			table.insert(found, { type = nil, rest = rest })
			i += 1
		end
	end
	return found
end

-- The signature of (fn name [..] -> R ...) or (fn [..] ...), and the name without <T>.
local function ofFn(node: Node): (Signature?, string?)
	local index = if token(node.items[2], "@native") then 3 else 2
	local name: string? = nil
	local generics: {[string]: boolean} = {}
	if node.items[index] and node.items[index].kind == "symbol" then
		local text = node.items[index].value
		local base, list = text:match("^([^<>]+)<([^<>]*)>$")
		name = base or text
		if list then
			for _, generic in list:split(",") do
				generics[generic] = true
			end
		end
		index += 1
	end
	local vector = node.items[index]
	if not vector or vector.kind ~= "vector" then
		return nil, nil
	end
	local result = if token(node.items[index + 1], "->") then node.items[index + 2] else nil
	return { generics = generics, parameters = parameters(vector), result = result }, name
end

-- The signatures of a module's functions, by the name that a caller uses.
local function ofModule(forms: {Node}): {[string]: Signature}
	local own: {[string]: Signature} = {}
	for _, form in forms do
		if form.kind == "list" and token(form.items[1], "fn") then
			local signature, name = ofFn(form)
			if signature and name then
				own[name] = signature
			end
		elseif form.kind == "list" and form.items[2] and form.items[1].kind == "symbol" then
			-- A later (local name ...) or (set M.name ...) replaces the function.
			local op, target = form.items[1].value, form.items[2]
			if op == "local" or op == "var" or op == "set" then
				own[target.value:gsub(":$", "")] = nil
			end
		end
	end
	local exported: {[string]: Signature} = {}
	local last = forms[#forms]
	if last and last.kind == "symbol" then
		for name, signature in own do
			local owner, field = name:match("^([^.]+)%.([^.]+)$")
			if owner == last.value and field then
				exported[field] = signature
			end
		end
	elseif last and last.kind == "map" then
		for i = 1, #last.items - 1, 2 do
			local key, value = last.items[i], last.items[i + 1]
			if value.kind == "symbol" and own[value.value] then
				local name = if token(key, ":") then value.value
					elseif key.kind == "string" then key.value
					else key.value:sub(2)
				exported[name] = own[value.value]
			end
		end
	end
	return exported
end

return { ofFn = ofFn, ofModule = ofModule }
