// Runs once, when the data volume is empty. Changing a password in mongo.env
// afterwards has no effect; use db.changeUserPassword() as root.
const admin = db.getSiblingDB("admin");
admin.createUser({
  user: "bandao",
  pwd: process.env.BANDAO_APP_PASSWORD,
  roles: [{ role: "readWrite", db: "bandao" }],
});
// `backup` only: `restore` can create users and so escalate to root.
admin.createUser({
  user: "backup_user",
  pwd: process.env.BANDAO_BACKUP_PASSWORD,
  roles: [{ role: "backup", db: "admin" }],
});
