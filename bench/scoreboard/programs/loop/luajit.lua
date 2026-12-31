-- 30,000,000 iterations of a numeric for loop with a modulo, a multiply and an add.
local started = os.clock()
local sum = 0
for i = 1, 30000000 do
    sum = sum + (i % 7) * 0.5
end
print(string.format("result=%.1f seconds=%.6f", sum, os.clock() - started))
