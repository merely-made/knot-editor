-- Typographer: every straight double quote in the document becomes a curly
-- one, alternating open and close, as one knot.source.edit per quote. The
-- edits apply together as one undo step (Knot macro packs MP3).
local source = context.extensions["knot.source"]
local open, close = "\226\128\156", "\226\128\157"
local opening = true
for i = 1, #source do
  if string.byte(source, i) == 34 then
    local text = opening and open or close
    command("knot.source.edit", (i - 1) .. " " .. i .. "\n" .. text)
    opening = not opening
  end
end
