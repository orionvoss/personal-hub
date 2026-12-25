CREATE INDEX mail_live_kind_id ON mail_objects(kind,id) WHERE deleted=0;
CREATE INDEX mail_live_account ON mail_objects(kind,json_extract(data,'$.account_id'),id) WHERE deleted=0;
CREATE INDEX material_live_kind ON material_entries(kind,id) WHERE deleted=0;
CREATE INDEX material_live_collection ON material_entries(json_extract(data,'$.collection'),id) WHERE deleted=0;
