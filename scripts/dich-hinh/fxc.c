#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
typedef struct B B; typedef struct { HRESULT(__stdcall*q)(B*,void*,void**);ULONG(__stdcall*a)(B*);ULONG(__stdcall*r)(B*);void*(__stdcall*p)(B*);SIZE_T(__stdcall*s)(B*);} V; struct B{V*v;};
typedef HRESULT(__stdcall*C)(const void*,SIZE_T,const char*,void*,void*,const char*,const char*,UINT,UINT,B**,B**);
/* fxc <hlsl> <entry> <target> <out> */
int main(int c,char**v){ HMODULE h=LoadLibraryA("d3dcompiler_47.dll"); C f=(C)GetProcAddress(h,"D3DCompile"); FILE*i=fopen(v[1],"rb"); fseek(i,0,2); long n=ftell(i); rewind(i); char*b=malloc(n); fread(b,1,n,i);
 B*o=0,*e=0; HRESULT r=f(b,n,v[1],0,(void*)1,v[2],v[3],(1<<15),0,&o,&e); if(e) fprintf(stderr,"%s\n",(char*)e->v->p(e)); if(r<0) return 1; FILE*w=fopen(v[4],"wb"); fwrite(o->v->p(o),1,o->v->s(o),w); fclose(w); printf("%s %s %d\n",v[2],v[3],(int)o->v->s(o)); return 0; }
