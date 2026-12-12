PRAGMA user_version = 3;

INSERT INTO groups (id, applied_json, draft_json)
VALUES (7, '{"id":7,"name":"Home","members":"All"}',
           '{"id":7,"name":"Home draft","members":"All"}');

INSERT INTO destinations (id, applied_json, rule_id, active_exit)
VALUES (12, '{"id":12,"name":"Example","kind":"Addresses","domains":[],"list_url":null,"ports":[],"resolvers":[],"internal":false,"read_only":null,"groups":[7],"exits":["wan"]}', 'rule-12', 'wan');

INSERT INTO address_entries (destination_id, value, origin_json, comment, first_seen, last_confirmed)
VALUES (12, '192.0.2.0/24', '"Manual"', 'Example range', 1700000000, 1700000000);

INSERT INTO exit_labels (exit_id, label) VALUES ('wan', 'Uplink');
INSERT INTO settings (key, value_json) VALUES ('migration-test', '{"kept":true}');
