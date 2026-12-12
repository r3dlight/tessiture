-- In the HTML pages, links between manuals point to the HTML pages.
function Link(link)
  link.target = link.target:gsub("^(MANUE?[AL]L?[%.%a]*)%.md", "%1.html")
  return link
end
