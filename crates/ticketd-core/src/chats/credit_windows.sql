SELECT t.sub_agent_id, w.history_start, w.history_end, w.activities_start, w.activities_end,
       t.state = 'running', w.writes, t.position
FROM (SELECT 1 FROM chat_step_windows WHERE chat_id = ?1 LIMIT 1) AS has_windows
CROSS JOIN chat_tools t
JOIN chat_step_windows w ON t.chat_id = w.chat_id AND t.id = w.tool_id
WHERE w.chat_id = ?1
