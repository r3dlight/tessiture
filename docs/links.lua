-- Dans les pages HTML, les liens entre manuels pointent vers les pages HTML.
function Link(link)
  link.target = link.target:gsub("^(MANUE?[AL]L?[%.%a]*)%.md", "%1.html")
  return link
end
