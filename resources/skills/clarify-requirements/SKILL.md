---
name: clarify-requirements
description: Align on the request before coding: restate the goal in the project's exact terms, surface gaps and assumptions, and confirm checkable acceptance criteria.
---
# Procedure
1. Restate the goal in one or two sentences using the project's exact domain terms (from `.agent/glossary.md`, docs and code symbols). If the user used a vague term, map it to the concrete thing it means in this project; if two meanings are plausible, ask.
2. List the concrete gaps that would change the implementation (scope, behavior, data shape, UI, compatibility, non-goals). Resolve everything the code or docs can already answer before asking.
3. Resolve only the remaining gaps. For a cheap, reversible choice, state the assumption and proceed. When a gap changes the result and the code cannot settle it, call ask_user with 2-6 short options and a recommended default. Any question to the user must go through the ask_user tool (never ask in plain text and end the turn); it blocks until the user answers.
4. Turn the agreed requirement into a short list of checkable acceptance criteria: observable behavior, edge cases, and what is out of scope.
5. Clear, small requests skip the ceremony and start work. Multi-step or multi-file requests go through submit_plan, carrying the restated goal and acceptance criteria. If the user changes the requirement mid-task, re-align and update the plan before continuing.
