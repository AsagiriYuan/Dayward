// node design/directions/build.cjs
// Produce an offline comparison. The original journal and its user data stay independent.
const fs=require('node:fs'), path=require('node:path')
const read=file=>fs.readFileSync(path.join(__dirname,file),'utf8').replaceAll('\r\n','\n')
function image(file) {
  const mime=file.endsWith('.svg')?'image/svg+xml':'image/png'
  return 'data:'+mime+';base64,'+fs.readFileSync(path.join(__dirname,file)).toString('base64')
}
const output=path.join(__dirname,'../../target/Dayward-Styles')
fs.mkdirSync(output,{recursive:true})
let source=read('../dayward-journal.html')
  .replace('dayward.journal.prototype.v1','dayward.comparison.v1')
  .replaceAll('localStorage.', 'parent.previewCache.')
  .replace("function finish(msg,id){save();","function finish(msg,id){activeMember=id;save();")
  .replace("section=Number(d.page);","section=Number(d.page);monthOpen=false;")
  .replace("let el=$('[data-edit=","let el=$('[data-select=\"'+id+'\"]')||$('[data-edit=")
  .replace('<html lang="zh-CN">','<html lang="zh-CN" data-design="__STYLE__">')
  .replace('</style>',()=>read('variants.css')+'\n</style>')
  .replace('\ndraw()\n</script>',()=> '\n'+read('variants.js')+'\ndraw()\n</script>')
  .replaceAll('icons/dayward-app.svg','@@APP@@')
  .replace('dayward-meadow.png','@@DAY@@').replace('dayward-night.png','@@NIGHT@@')
if(!source.includes('function coastBoard('))throw Error('Journal template has changed')
const assets={APP:image('../icons/dayward-app.svg'),DAY:image('../dayward-meadow.png'),NIGHT:image('../dayward-night.png'),SEA:image('tide.png'),DUSK:image('tide-night.png')}
const stringify=o=>JSON.stringify(o).replaceAll('<','\\u003c')
const shell=read('compare.html.in').replace('/*DATA*/null',()=>stringify({source,assets}))
fs.writeFileSync(path.join(output,'Dayward-Styles.html'),shell)
console.log('Offline comparison built in',output)
