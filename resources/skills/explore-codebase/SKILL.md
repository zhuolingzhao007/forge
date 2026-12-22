---
name: explore-codebase
description: Locate the files that govern a requested behavior before editing.
---
# Procedure
1. Translate the request into searchable symbols and file paths.
2. Use list_files/search_code, then read_file on the smallest relevant set (use offset/limit for large files).
3. Trace how the code actually works: follow the runtime flow across modules and cite real file:line evidence. Never invent a caller or an API.
4. Record evidence paths before proposing edits.
5. Do not edit files during exploration.
