document.addEventListener("click",async event=>{
 const button=event.target.closest("[data-copy]");
 if(!button)return;
 try{await navigator.clipboard.writeText(button.dataset.copy);button.textContent="已复制"}
 catch{button.textContent="请手动复制"}
 setTimeout(()=>button.textContent="复制",2000)
});
window.addEventListener("pageshow",event=>{if(event.persisted)location.reload()});
