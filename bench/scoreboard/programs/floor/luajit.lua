-- 10,000,000 calls of math.floor on a non-integer argument.
local started = os.clock()
local sum = 0
for i = 1, 10000000 do
    sum = sum + math.floor(i / 3)
end
print(string.format("result=%.0f seconds=%.6f", sum, os.clock() - started))
